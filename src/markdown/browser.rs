//! Optional, read-only loopback preview of one explicitly selected buffer.
//! Only the latest source is kept. HTML rendering runs off the editor thread.
use super::*;
use images::Images;
use pulldown_cmark::{html, Event, Parser, Tag, TagEnd};
use std::io::{BufRead, BufReader, Read};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

const PAGE: &str = include_str!("preview.html");

#[derive(Clone)]
struct View {
    revision: u64,
    version: u64,
    path: Option<PathBuf>,
    row: usize,
    source: Arc<str>,
}

pub(super) struct Browser {
    pub id: u64,
    url: String,
    view: Arc<Mutex<View>>,
}

impl Browser {
    pub fn start(id: u64, doc: &Document) -> io::Result<Self> {
        let socket = TcpListener::bind(("127.0.0.1", 0))?;
        socket.set_nonblocking(true)?;
        let host = socket.local_addr()?.to_string();
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
        let token = format!("{:032x}", u128::from_be_bytes(bytes));
        let url = format!("http://{host}/{token}/");
        let view = Arc::new(Mutex::new(View {
            revision: doc.revision,
            version: 0,
            path: doc.path.clone(),
            row: doc.row,
            source: doc.lsp_text().into(),
        }));
        let weak = Arc::downgrade(&view);
        thread::Builder::new()
            .name("markdown-preview".into())
            .spawn(move || {
                let mut images = Images::default();
                while weak.strong_count() != 0 {
                    match socket.accept() {
                        Ok((stream, _)) => {
                            let Some(view) = weak.upgrade() else {
                                break;
                            };
                            let current = view.lock().unwrap().clone();
                            drop(view);
                            let _ = respond(stream, &host, &token, current, &mut images);
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(40))
                        }
                        Err(_) => break,
                    }
                }
            })?;
        Ok(Self { id, url, view })
    }

    pub fn update(&self, doc: &Document) {
        let mut view = self.view.lock().unwrap();
        if view.revision != doc.revision || view.path != doc.path {
            view.path.clone_from(&doc.path);
            view.version = view.version.wrapping_add(1);
            view.source = doc.lsp_text().into();
            view.revision = doc.revision;
        }
        view.row = doc.row;
    }

    pub fn launch(&self) -> io::Result<()> {
        let launcher = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let mut child = Command::new(launcher)
            .arg(&self.url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

fn document(text: &str, path: Option<&Path>, images: &mut Images) -> (String, Vec<usize>) {
    images.begin(path);
    let mut image_stack = Vec::new();
    let offsets: Vec<_> = text.match_indices('\n').map(|(i, _)| i).collect();
    let mut rows = vec![];
    let events = Parser::new_ext(text, options())
        .into_offset_iter()
        .map(|(event, span)| {
            if matches!(
                event,
                Event::Start(
                    Tag::Heading { .. }
                        | Tag::Paragraph
                        | Tag::Item
                        | Tag::CodeBlock(_)
                        | Tag::TableHead
                        | Tag::TableRow
                )
            ) {
                rows.push(offsets.partition_point(|&offset| offset < span.start));
            }
            match event {
                Event::Html(s) | Event::InlineHtml(s) => {
                    let row = offsets.partition_point(|&offset| offset < span.start);
                    Event::InlineHtml(images.markup(&s, row, &mut rows).into())
                }
                Event::Start(Tag::Link { .. }) => Event::InlineHtml("<span class=\"link\">".into()),
                Event::End(TagEnd::Link) => Event::InlineHtml("</span>".into()),
                Event::Start(Tag::Image {
                    link_type,
                    dest_url,
                    title,
                    id,
                }) => {
                    let url = images.resolve(&dest_url);
                    image_stack.push(url.is_some());
                    if let Some(url) = url {
                        Event::Start(Tag::Image {
                            link_type,
                            dest_url: url.into(),
                            title,
                            id,
                        })
                    } else {
                        Event::InlineHtml("<span class=\"image\">Image · ".into())
                    }
                }
                Event::End(TagEnd::Image) => {
                    if image_stack.pop() == Some(true) {
                        Event::End(TagEnd::Image)
                    } else {
                        Event::InlineHtml("</span>".into())
                    }
                }
                _ => event,
            }
        });
    let mut body = String::new();
    html::push_html(&mut body, events);
    images.finish();
    (body, rows)
}

fn respond(
    mut stream: TcpStream,
    host: &str,
    token: &str,
    view: View,
    images: &mut Images,
) -> io::Result<()> {
    // Accepted sockets can inherit the nonblocking listener flag on macOS.
    // Wait for the complete request up to the configured deadline.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_millis(750)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut lines = BufReader::new((&stream).take(8192)).lines();
    let Some(Ok(request)) = lines.next() else {
        return Ok(());
    };
    let mut expected_host = false;
    loop {
        let Some(Ok(header)) = lines.next() else {
            return Ok(());
        };
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("host") {
                expected_host = value.trim() == host;
            }
        }
    }
    let path = request
        .strip_prefix("GET ")
        .and_then(|s| s.strip_suffix(" HTTP/1.1"))
        .filter(|_| expected_host)
        .and_then(|s| s.strip_prefix(&format!("/{token}/")));
    if let Some(image) = path.and_then(|route| images.get(route)) {
        // Even when navigated to directly, an SVG is an isolated image.
        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: sandbox; default-src 'none'; style-src 'unsafe-inline'\r\nCross-Origin-Resource-Policy: same-origin\r\nConnection: close\r\n\r\n",image.mime,image.data.len())?;
        return stream.write_all(&image.data);
    }
    let (kind, body) = match path {
        Some("") => ("text/html", PAGE.replace("__NONCE__", token)),
        Some(route) if route.starts_with("view?rev=") => {
            let mut data = serde_json::json!({"row":view.row,"revision":view.version});
            if route[9..].parse::<u64>().ok() != Some(view.version) {
                let (body, rows) = document(&view.source, view.path.as_deref(), images);
                data["html"] = body.into();
                data["rows"] = rows.into();
            }
            ("application/json", data.to_string())
        }
        _ => {
            return stream.write_all(
                b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
            )
        }
    };
    write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; connect-src 'self'; img-src 'self'; script-src 'nonce-{token}'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'\r\nConnection: close\r\n\r\n",body.len())?;
    stream.write_all(body.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headings_and_tables_keep_source_rows_and_disallow_active_content() {
        let md = "# Title\n\n## Section\n\n| A | B |\n|:--|--:|\n|1|**2**|\n\n<script>alert(1)</script>\n\n[Link](https://example.com) ![Alt](remote.png)";
        let (html, rows) = document(md, None, &mut Images::default());
        assert!(html.contains("<h1>Title</h1>") && html.contains("<h2>Section</h2>"));
        assert!(html.contains("<td style=\"text-align: right\"><strong>2</strong>"));
        assert_eq!(rows, vec![0, 2, 4, 6, 10]);
        assert!(html.contains("&lt;script&gt;") && html.contains("Alt"));
        assert!(!html.contains("<script") && !html.contains("<img") && !html.contains("href="));
    }

    fn fetch(browser: &Browser, route: &str, valid: bool) -> String {
        let (host, path) = browser
            .url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let prefix = if valid { path } else { "missing/" };
        write!(
            stream,
            "GET /{prefix}{route} HTTP/1.1\r\nHost: {host}\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn browser_preview_is_pinned_and_only_sends_changed_content() {
        let mut e = Editor::new(Document::from_text("# Sample"));
        let b = Browser::start(e.buffer_ids[0], &e.doc).unwrap();
        assert!(fetch(&b, "", true).contains("Follow cursor"));
        assert!(fetch(&b, "view?rev=-1", false).starts_with("HTTP/1.1 404"));
        assert!(fetch(&b, "view?rev=-1", true).contains("<h1>Sample</h1>"));
        assert!(!fetch(&b, "view?rev=0", true).contains("html"));
        e.markdown.browser = Some(b);
        e.doc.lines[0].push('!');
        e.doc.invalidate_syntax_from(0);
        e.open("other-preview-test.md".into());
        e.sync_markdown_browser();
        assert!(
            fetch(e.markdown.browser.as_ref().unwrap(), "view?rev=0", true)
                .contains("<h1>Sample!</h1>")
        );
        e.command("md stop");
        assert!(e.markdown.browser.is_none());
    }
}

#[cfg(test)]
mod image_tests {
    use super::*;
    #[test]
    fn readme_and_inline_images_use_scoped_assets_and_safe_markup() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md");
        let mut images = Images::default();
        let text = std::fs::read_to_string(&path).unwrap();
        let (html, rows) = document(&text, Some(&path), &mut images);
        assert!(
            html.contains("<picture>")
                && html.contains("srcset=\"image/")
                && html.contains("<img src=\"image/")
        );
        assert!(html.contains("alt=\"Vimacs\" width=\"300\""));
        assert_eq!(&rows[..3], &[0, 7, 8]);
        let md = r#"![Icon](assets/vimacs-dark.svg)
<img src="assets/vimacs-dark.svg" onerror="bad()" alt="&quot; test">
<img src="https://example.org/missing.png" alt="offline">"#;
        let (html, _) = document(md, Some(&path), &mut images);
        assert_eq!(html.matches("<img ").count(), 2, "{html}");
        assert!(html.contains("&quot; test") && html.contains("offline"));
        assert!(!html.contains("onerror") && !html.contains("example.org"));
    }
}
