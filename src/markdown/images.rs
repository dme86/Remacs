//! Only image references found while rendering can produce a URL. HTTP
//! requests look up a content digest, never a path supplied by the browser.
use super::*;
use percent_encoding::percent_decode_str;
use quick_xml::{
    escape::{escape, unescape},
    events::{BytesStart, Event as Xml},
    Reader,
};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::time::SystemTime;

const MAX_IMAGE: u64 = 12 * 1024 * 1024;
const MAX_TOTAL: u64 = 32 * 1024 * 1024;

pub(super) struct Image {
    pub mime: &'static str,
    pub data: Vec<u8>,
    url: String,
    modified: Option<SystemTime>,
    used: bool,
}

#[derive(Default)]
pub(super) struct Images {
    root: Option<PathBuf>,
    files: HashMap<PathBuf, Image>,
    size: u64,
}

impl Images {
    pub fn begin(&mut self, document: Option<&Path>) {
        self.root = document.and_then(|p| p.parent()).and_then(|p| {
            if p.as_os_str().is_empty() {
                env::current_dir().ok()
            } else {
                p.canonicalize().ok()
            }
        });
        self.size = 0;
        for image in self.files.values_mut() {
            image.used = false;
        }
    }

    pub fn finish(&mut self) {
        self.files.retain(|_, image| image.used);
    }

    pub fn get(&self, url: &str) -> Option<&Image> {
        self.files.values().find(|image| image.url == url)
    }

    pub fn resolve(&mut self, src: &str) -> Option<String> {
        let root = self.root.as_ref()?;
        let source = src.trim().split(['?', '#']).next()?;
        let decoded = percent_decode_str(source).decode_utf8().ok()?;
        if decoded.contains([':', '\\']) || decoded.chars().any(char::is_control) {
            return None;
        }
        let relative = Path::new(decoded.as_ref());
        if !relative.components().all(|c| {
            matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        }) {
            return None;
        }
        let path = root.join(relative).canonicalize().ok()?;
        if !path.starts_with(root) {
            return None;
        }
        let mime = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "jpeg" | "jpg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            "avif" => "image/avif",
            _ => return None,
        };
        let meta = fs::metadata(&path).ok()?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_IMAGE {
            return None;
        }
        let modified = meta.modified().ok();
        if let Some(image) = self.files.get_mut(&path) {
            if image.used {
                return Some(image.url.clone());
            }
            if modified.is_some()
                && image.modified == modified
                && image.data.len() as u64 == meta.len()
            {
                if self.size + meta.len() > MAX_TOTAL {
                    return None;
                }
                self.size += meta.len();
                image.used = true;
                return Some(image.url.clone());
            }
        }
        let limit = MAX_IMAGE.min(MAX_TOTAL - self.size);
        if meta.len() > limit {
            return None;
        }
        let mut data = Vec::new();
        fs::File::open(&path)
            .ok()?
            .take(limit + 1)
            .read_to_end(&mut data)
            .ok()?;
        if data.len() as u64 > limit || !matches_type(mime, &data) {
            return None;
        }
        self.size += data.len() as u64;
        let url = format!("image/{:x}", Sha256::digest(&data));
        self.files.insert(
            path,
            Image {
                mime,
                data,
                url: url.clone(),
                modified,
                used: true,
            },
        );
        Some(url)
    }

    // Rebuild a small set of README elements. No input attributes, styles
    // or URLs are copied into the page without validation and escaping.
    pub fn markup(&mut self, raw: &str, first_row: usize, rows: &mut Vec<usize>) -> String {
        let mut reader = Reader::from_str(raw);
        reader.config_mut().check_end_names = false;
        reader.config_mut().allow_unmatched_ends = true;
        let mut out = String::new();
        let mut row = first_row;
        loop {
            let start = reader.buffer_position() as usize;
            let event = reader.read_event();
            let fragment = &raw[start..reader.buffer_position() as usize];
            match event {
                Ok(Xml::Start(tag) | Xml::Empty(tag)) => {
                    let name = tag.name().as_ref().to_ascii_lowercase();
                    match name.as_str() {
                        "img" => {
                            let alt = attribute(&tag, "alt").unwrap_or_default();
                            let alt = escape(alt);
                            if let Some(url) = attribute(&tag, "src").and_then(|s| self.resolve(&s))
                            {
                                out.push_str(&format!("<img src=\"{url}\" alt=\"{alt}\""));
                                if let Some(w) = attribute(&tag, "width")
                                    .and_then(|s| s.parse::<u16>().ok())
                                    .filter(|w| *w > 0)
                                {
                                    out.push_str(&format!(" width=\"{w}\""));
                                }
                                out.push('>');
                            } else {
                                out.push_str(&format!(
                                    "<span class=\"image\">Image · {alt}</span>"
                                ));
                            }
                        }
                        "source" => {
                            let media = attribute(&tag, "media")
                                .unwrap_or_default()
                                .to_ascii_lowercase()
                                .replace(' ', "");
                            if matches!(
                                media.as_str(),
                                "(prefers-color-scheme:dark)" | "(prefers-color-scheme:light)"
                            ) {
                                if let Some(url) =
                                    attribute(&tag, "srcset").and_then(|s| self.resolve(&s))
                                {
                                    out.push_str(&format!(
                                        "<source media=\"{media}\" srcset=\"{url}\">"
                                    ));
                                }
                            }
                        }
                        "br" => out.push_str("<br>"),
                        name if supported(name) => {
                            out.push_str(&format!("<{name}"));
                            if name == "p" || name.starts_with('h') {
                                rows.push(row);
                                if attribute(&tag, "align")
                                    .is_some_and(|s| s.eq_ignore_ascii_case("center"))
                                {
                                    out.push_str(" class=\"center\"");
                                }
                            }
                            out.push('>');
                        }
                        _ => out.push_str(&escape(fragment)),
                    }
                }
                Ok(Xml::End(tag)) => {
                    let name = tag.name().as_ref().to_ascii_lowercase();
                    if supported(&name) {
                        out.push_str(&format!("</{name}>"));
                    } else {
                        out.push_str(&escape(fragment));
                    }
                }
                Ok(Xml::Eof) => break,
                Ok(Xml::GeneralRef(_)) => out.push_str(&escape(
                    unescape(fragment).unwrap_or_else(|_| fragment.into()),
                )),
                Ok(_) => out.push_str(&escape(fragment)),
                Err(_) => {
                    out.push_str(&escape(&raw[start..]));
                    break;
                }
            }
            row += fragment.matches('\n').count();
        }
        out
    }
}

pub(super) fn supported(name: &str) -> bool {
    matches!(
        name,
        "picture" | "p" | "strong" | "em" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
    )
}

pub(super) fn attribute(tag: &BytesStart<'_>, key: &str) -> Option<String> {
    let attr = tag
        .html_attributes()
        .flatten()
        .find(|a| a.key.as_ref().eq_ignore_ascii_case(key))?;
    let value = attr.value.as_ref();
    Some(
        unescape(value)
            .unwrap_or_else(|_| value.into())
            .into_owned(),
    )
}

fn matches_type(mime: &str, data: &[u8]) -> bool {
    match mime {
        "image/png" => data.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => data.starts_with(b"\xff\xd8\xff"),
        "image/gif" => data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a"),
        "image/webp" => data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP"),
        "image/avif" => matches!(data.get(4..12), Some(b"ftypavif" | b"ftypavis")),
        "image/svg+xml" => {
            let mut reader = Reader::from_reader(data);
            let mut buf = Vec::new();
            loop {
                match reader.read_event_into(&mut buf) {
                    Ok(Xml::Start(tag) | Xml::Empty(tag)) => return tag.name().as_ref() == "svg",
                    Ok(Xml::Decl(_) | Xml::Comment(_) | Xml::DocType(_)) => {}
                    Ok(Xml::Text(s)) if s.trim().is_empty() => {}
                    _ => return false,
                }
                buf.clear();
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_referenced_local_images_survive_each_render() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("docs");
        fs::create_dir(&dir).unwrap();
        let doc = dir.join("help.md");
        let sample = b"<svg xmlns='http://www.w3.org/2000/svg'/>";
        fs::write(dir.join("a b.svg"), sample).unwrap();
        fs::write(temp.path().join("outside.svg"), sample).unwrap();
        fs::write(dir.join("bad.png"), "non-image").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("../outside.svg", dir.join("symlink.svg")).unwrap();
        let mut images = Images::default();
        images.begin(Some(&doc));
        for path in [
            "../outside.svg",
            "%2e%2e/outside.svg",
            "symlink.svg",
            "/outside.svg",
            "bad.png",
            "https://example.org/a.svg",
            "//example.org/a.svg",
            "data:image/svg+xml,test",
        ] {
            assert!(images.resolve(path).is_none(), "{path}");
        }
        let url = images.resolve("./a%20b.svg#fragment").unwrap();
        assert_eq!(images.resolve("a b.svg").unwrap(), url);
        images.finish();
        assert_eq!(images.get(&url).unwrap().data, sample);
        images.begin(Some(&doc));
        images.finish();
        assert!(images.get(&url).is_none());
    }
}
