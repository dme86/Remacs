//! Cursor help shares the existing LSP transport and completion snapshot.
use super::*;
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Page {
    pub title: String,
    pub label: String,
    pub active: Option<(usize, usize)>,
    pub parameter: String,
    pub docs: String,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Book {
    pub pages: Vec<Page>,
    pub selected: usize,
    pub scroll: usize,
}

impl From<Page> for Book {
    fn from(page: Page) -> Self {
        Self {
            pages: vec![page],
            ..Default::default()
        }
    }
}

pub(super) fn clean(s: &str, limit: usize) -> String {
    s.chars()
        .take(limit)
        .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
        .collect()
}

fn docs(value: &Value) -> String {
    clean(
        value
            .as_str()
            .or_else(|| value["value"].as_str())
            .unwrap_or(""),
        6000,
    )
}

pub(super) fn completion(item: &Value) -> Option<Book> {
    let docs = docs(&item["documentation"]);
    if docs.trim().is_empty() {
        return None;
    }
    let title = clean(
        item["detail"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| item["label"].as_str())
            .unwrap_or("Completion"),
        180,
    );
    Some(
        Page {
            title,
            docs,
            ..Default::default()
        }
        .into(),
    )
}

// LSP parameter label offsets are UTF-16, even for servers that negotiate
// UTF-8 document positions. Reject malformed or split-surrogate boundaries.
fn parameter_span(label: &str, params: &[Value], active: usize) -> Option<(usize, usize)> {
    let chars: Vec<_> = label.chars().collect();
    let mut from = label.find('(').map_or(0, |i| label[..=i].chars().count());
    for (i, p) in params.iter().enumerate().take(active.checked_add(1)?) {
        let span = &p["label"];
        let (start, end) = if let Some(name) = span.as_str() {
            let word: Vec<_> = name.chars().collect();
            if word.is_empty() {
                return None;
            }
            let start = from
                + chars
                    .get(from..)?
                    .windows(word.len())
                    .position(|v| v == word)?;
            (start, start + word.len())
        } else {
            let index = |v: &Value| {
                let offset = usize::try_from(v.as_u64()?).ok()?;
                let col = lsp::char_index(&chars, offset, lsp::Encoding::Utf16);
                (lsp::character_offset(&chars, col, lsp::Encoding::Utf16) == offset).then_some(col)
            };
            (index(&span[0])?, index(&span[1])?)
        };
        if i == active {
            return (start < end).then_some((start, end));
        }
        from = end;
    }
    None
}

pub(super) fn signatures(value: &Value) -> Option<Book> {
    let mut book = Book::default();
    let chosen = value["activeSignature"].as_u64().unwrap_or(0) as usize;
    for (i, sig) in value["signatures"].as_array()?.iter().take(32).enumerate() {
        let Some(label) = sig["label"].as_str().filter(|l| !l.trim().is_empty()) else {
            continue;
        };
        let label = clean(label, 2048);
        let params = sig["parameters"].as_array().map_or(&[][..], Vec::as_slice);
        let current = sig["activeParameter"]
            .as_u64()
            .or_else(|| value["activeParameter"].as_u64())
            .unwrap_or(0) as usize;
        let active = parameter_span(&label, params, current);
        let parameter = params
            .get(current)
            .map_or_else(String::new, |p| docs(&p["documentation"]));
        let title = if current < params.len() {
            format!("Argument {}/{}", current + 1, params.len())
        } else {
            "Signature".into()
        };
        if i == chosen {
            book.selected = book.pages.len();
        }
        book.pages.push(Page {
            title,
            label,
            active,
            parameter,
            docs: docs(&sig["documentation"]),
        });
    }
    (!book.pages.is_empty()).then_some(book)
}

#[derive(Default)]
pub(super) struct State {
    pub hover: Option<Book>,
    pub signature: Option<Book>,
    pub due: Option<Instant>,
    pub pending: Option<PendingCompletion>,
    pub resolve_due: Option<Instant>,
    pub disabled: bool,
}

impl Editor {
    pub(super) fn visible_help(&self) -> Option<&Book> {
        self.help
            .hover
            .as_ref()
            .or_else(|| {
                if !self.popups.docs {
                    return None;
                }
                let menu = self.completion_menu.as_ref()?;
                menu.items.get(menu.selected)?.help.as_ref()
            })
            .or(self.help.signature.as_ref())
    }

    pub(super) fn help_key(&mut self, key: KeyEvent) -> bool {
        let scroll =
            key.modifiers == KeyModifiers::ALT && matches!(key.code, KeyCode::Up | KeyCode::Down);
        let cycle =
            key.modifiers == KeyModifiers::ALT && matches!(key.code, KeyCode::Char('[' | ']'));
        if !scroll && !cycle {
            return false;
        }
        let Some(book) = self
            .help
            .hover
            .as_mut()
            .or_else(|| {
                if !self.popups.docs {
                    return None;
                }
                let menu = self.completion_menu.as_mut()?;
                menu.items.get_mut(menu.selected)?.help.as_mut()
            })
            .or(self.help.signature.as_mut())
        else {
            return false;
        };
        if scroll {
            let delta = if key.code == KeyCode::Down { 3 } else { -3 };
            book.scroll = book
                .scroll
                .saturating_add_signed(delta)
                .min(self.screen.help.max_scroll());
        } else {
            let n = book.pages.len();
            book.selected = (book.selected
                + if key.code == KeyCode::Char(']') {
                    1
                } else {
                    n - 1
                })
                % n;
            book.scroll = 0;
        }
        true
    }

    pub(super) fn dismiss_help(&mut self) {
        self.help.hover = None;
        self.help.signature = None;
        self.help.due = None;
        self.help.pending = None;
        self.lsp.cancel_signature();
    }

    pub(super) fn schedule_resolve(&mut self) {
        self.help.resolve_due = self
            .completion_menu
            .as_ref()
            .and_then(|menu| menu.items.get(menu.selected))
            .filter(|item| self.popups.docs && !item.raw.is_null())
            .map(|_| Instant::now() + Duration::from_millis(100));
    }

    pub(super) fn schedule_signature(&mut self, trigger: bool) {
        let continuing =
            self.help.signature.is_some() || self.help.pending.is_some() || self.help.due.is_some();
        if self.help.disabled || !self.completion_eligible() || !(trigger || continuing) {
            self.dismiss_help();
            return;
        }
        self.lsp.cancel_signature();
        self.help.pending = None;
        if trigger {
            self.help.signature = None;
        }
        self.help.due =
            Some(Instant::now() + Duration::from_millis(if trigger { 55 } else { 130 }));
    }

    pub(super) fn signature_action(&mut self, args: &str) {
        match args {
            "on" | "off" => {
                self.help.disabled = args == "off";
                self.dismiss_help();
                self.message = format!("Automatic signature help {args}");
            }
            "" => {
                self.dismiss_completion();
                self.request_signature(true);
            }
            _ => self.message = "Usage: signature [on|off]".into(),
        }
    }

    fn request_signature(&mut self, manual: bool) {
        self.help.due = None;
        let Some(path) = self.doc.path.clone() else {
            if manual {
                self.message = "Signature help requires a named file".into();
            }
            return;
        };
        let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let Ok(Some(config)) = self.with_lua(10, |_| self.lsp_plugin.server_for(&path, &cwd))
        else {
            if manual {
                self.message = "No language server configured for this file".into();
            }
            return;
        };
        self.sync_lsp_documents();
        let cursor = (self.doc.row, self.doc.col);
        let revision = self.doc.revision;
        if matches!(
            self.lsp.request(
                &config,
                &path,
                revision,
                cursor.0,
                cursor.1,
                RequestKind::Signature
            ),
            Ok(true)
        ) {
            self.help.pending = Some(PendingCompletion {
                context: CompletionContext {
                    origin: lsp::absolute(&path),
                    revision,
                    cursor,
                },
                since: Instant::now(),
                manual,
            });
            self.lsp.flush(&self.lsp_present);
        } else {
            self.dismiss_help();
            if manual {
                self.message = "No signature help provider available".into();
            }
        }
    }

    pub(super) fn receive_signature(&mut self, context: CompletionContext, book: Option<Book>) {
        let Some(pending) = self.help.pending.as_ref().filter(|p| p.context == context) else {
            return;
        };
        let manual = pending.manual;
        self.help.pending = None;
        if self.doc.revision != context.revision
            || (self.doc.row, self.doc.col) != context.cursor
            || !self
                .doc
                .path
                .as_ref()
                .is_some_and(|p| lsp::absolute(p) == context.origin)
            || !(self.completion_eligible() || manual && self.mode == Mode::Normal)
        {
            return;
        }
        if manual && book.is_none() {
            self.message = "No signature at cursor".into();
        }
        self.help.signature = book;
    }

    pub(super) fn poll_help(&mut self) {
        if self.help.resolve_due.is_some_and(|d| Instant::now() >= d) {
            self.help.resolve_due = None;
            if let Some(menu) = &self.completion_menu {
                if let Some(item) = menu.items.get(menu.selected) {
                    self.lsp.resolve(&menu.context, menu.selected, &item.raw);
                }
            }
        }
        if self
            .help
            .pending
            .as_ref()
            .is_some_and(|p| p.since.elapsed() >= COMPLETION_TIMEOUT)
        {
            self.dismiss_help();
        }
        if self.help.due.is_some_and(|d| Instant::now() >= d) {
            if self.completion_eligible() {
                self.request_signature(false);
            } else {
                self.dismiss_help();
            }
        }
    }

    pub(super) fn show_hover_help(&mut self, text: &str) {
        self.help.hover = Some(
            Page {
                title: "Documentation".into(),
                docs: clean(text, 6000),
                ..Default::default()
            }
            .into(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn key(e: &mut Editor, code: KeyCode) {
        e.key(KeyEvent::new(code, KeyModifiers::NONE), 22);
    }

    fn input(text: &str) -> Editor {
        let mut doc = Document::from_text(text);
        doc.path = Some("test.lua".into());
        doc.end();
        let mut e = Editor::new(doc);
        e.begin_insert();
        e
    }

    #[test]
    fn signatures_decode_offsets_and_choose_parameter_docs() {
        let result=signatures(&json!({"activeSignature":1,"activeParameter":0,"signatures":[
            {"label":"f(x, x)","activeParameter":1,"parameters":[{"label":"x"},{"label":"x"}]},
            {"label":"f(🙂, n)","activeParameter":1,"parameters":[{"label":[2,4]},
                {"label":[6,7],"documentation":{"kind":"markdown","value":"count"}}],"documentation":"Call f"}
        ]})).unwrap();
        assert_eq!(result.selected, 1);
        assert_eq!(result.pages[0].active, Some((5, 6)));
        assert_eq!(result.pages[1].active, Some((5, 6)));
        assert_eq!(result.pages[1].parameter, "count");
        assert_eq!(result.pages[1].docs, "Call f");
        assert!(parameter_span("f(🙂)", &[json!({"label":[2,3]})], 0).is_none());
        assert!(signatures(&Value::Null).is_none());
    }

    #[test]
    fn typing_debounces_and_cancel_blocks_late_signature() {
        let mut e = input("f");
        key(&mut e, KeyCode::Char('('));
        assert!(e.help.due.is_some());
        key(&mut e, KeyCode::Char('a'));
        assert!(e.help.due.is_some());
        let context = CompletionContext {
            origin: lsp::absolute(e.doc.path.as_ref().unwrap()),
            revision: e.doc.revision,
            cursor: (0, 3),
        };
        e.help.pending = Some(PendingCompletion {
            context: context.clone(),
            manual: false,
            since: Instant::now(),
        });
        e.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL), 22);
        e.receive_signature(
            context,
            signatures(&json!({"signatures":[{"label":"f(x)"}]})),
        );
        assert!(e.visible_help().is_none() && e.help.due.is_none());
        assert_eq!(e.mode, Mode::Insert);
        e.command("signature off");
        key(&mut e, KeyCode::Char(','));
        assert!(e.help.due.is_none());
        e.command("signature on");
        key(&mut e, KeyCode::Char(','));
        assert!(e.help.due.is_some());
        key(&mut e, KeyCode::Esc);
        assert!(e.help.due.is_none());
    }

    #[test]
    fn overloads_and_scroll_leave_text_and_cursor_untouched() {
        let mut e = input("f(");
        e.help.signature = signatures(
            &json!({"signatures":[{"label":"f()"},{"label":"f(n)","documentation":"hello ".repeat(120)}]}),
        );
        e.key(KeyEvent::new(KeyCode::Char(']'), KeyModifiers::ALT), 10);
        assert_eq!(e.visible_help().unwrap().selected, 1);
        e.draw_at(&mut Vec::new(), 60, 12).unwrap();
        e.key(KeyEvent::new(KeyCode::Down, KeyModifiers::ALT), 10);
        assert!(e.visible_help().unwrap().scroll > 0);
        e.key(KeyEvent::new(KeyCode::Char('['), KeyModifiers::ALT), 10);
        assert_eq!(e.visible_help().unwrap().selected, 0);
        assert_eq!(e.doc.lsp_text(), "f(");
        assert_eq!(e.doc.col, 2);
        assert!(!e.doc.dirty);
    }

    #[test]
    fn completion_docs_switch_and_closing_help_restores_lower_split() {
        let mut e = input("");
        e.screen.size = Some((116, 35));
        e.command("split");
        e.begin_insert();
        let mut screen = vt100::Parser::new(35.try_into().unwrap(), 116.try_into().unwrap(), 0);
        let frame = |e: &mut Editor, screen: &mut vt100::Parser| {
            let mut out = Vec::new();
            e.draw_at(&mut out, 116, 35).unwrap();
            screen.process(&out);
            screen.screen().contents()
        };
        let initial = frame(&mut e, &mut screen);
        let context = CompletionContext {
            origin: lsp::absolute(e.doc.path.as_ref().unwrap()),
            revision: 0,
            cursor: (0, 0),
        };
        e.completion_pending = Some(PendingCompletion {
            context: context.clone(),
            since: Instant::now(),
            manual: false,
        });
        e.show_completions(context,lsp::Encoding::Utf16,completion::parse(&json!([
            {"label":"alpha","documentation":{"value":"```lua\nfunction alpha()\n```\n---\nFirst docs"}},
            {"label":"beta","documentation":"Next docs"}
        ])));
        let first = frame(&mut e, &mut screen);
        assert!(first.contains("First docs") && first.contains("function alpha()"));
        assert!(!first.contains("```"));
        assert!(first.lines().take(17).eq(initial.lines().take(17)));
        key(&mut e, KeyCode::Down);
        let second = frame(&mut e, &mut screen);
        assert!(!second.contains("First docs") && second.contains("Next docs"));
        e.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL), 16);
        let final_frame = frame(&mut e, &mut screen);
        assert!(final_frame.lines().take(34).eq(initial.lines().take(34)));
    }

    #[test]
    #[ignore = "requires lua-language-server on PATH"]
    fn actual_lua_ls_resolves_require_then_shows_signature_and_hover() {
        let root = env::temp_dir().join(format!("vimacs-lua-docs-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("sample.lua");
        std::fs::write(&path, "requ").unwrap();
        std::fs::write(root.join(".luarc.json"), "{}").unwrap();
        let mut e = Editor::new(Document::open(path).unwrap());
        e.doc.end();
        e.begin_insert();
        let wait = |e: &mut Editor, ready: fn(&Editor) -> bool| {
            let start = Instant::now();
            while !ready(e) && start.elapsed() < Duration::from_secs(8) {
                e.poll_lsp();
                std::thread::sleep(Duration::from_millis(40));
            }
            assert!(
                ready(e),
                "Timeout at column {}, status {}, menu {:?}",
                e.doc.col,
                e.message,
                e.completion_menu.as_ref().map(|m| &m.labels)
            );
        };
        e.completion_due = Some(Instant::now());
        wait(&mut e, |e| e.completion_menu.is_some());
        let index = e
            .completion_menu
            .as_ref()
            .unwrap()
            .items
            .iter()
            .position(|i| i.label.starts_with("require"))
            .unwrap();
        for _ in 0..index {
            key(&mut e, KeyCode::Down);
        }
        wait(&mut e, |e| e.visible_help().is_some());
        let mut out = Vec::new();
        e.draw_at(&mut out, 125, 32).unwrap();
        let mut screen = vt100::Parser::new(32.try_into().unwrap(), 125.try_into().unwrap(), 0);
        screen.process(&out);
        let preview = screen.screen().contents();

        assert!(preview.contains("function require") && preview.contains("loaderdata"));
        key(&mut e, KeyCode::Tab);
        assert_eq!(e.doc.lsp_text(), "require");
        key(&mut e, KeyCode::Char('('));
        wait(&mut e, |e| e.help.signature.is_some());
        let page = &e.help.signature.as_ref().unwrap().pages[0];
        assert_eq!(page.active, Some((17, 32)));
        e.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL), 22);
        assert!(e.visible_help().is_none());
        e.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL), 22);
        wait(&mut e, |e| e.help.signature.is_some());
        key(&mut e, KeyCode::Esc);
        e.doc.col = 2;
        key(&mut e, KeyCode::Char('K'));
        wait(&mut e, |e| e.help.hover.is_some());
        assert!(e.visible_help().unwrap().pages[0].docs.contains("require"));
        key(&mut e, KeyCode::Esc);
        e.doc.end();
        e.begin_insert();
        for ch in "'test')\nstring.sub(".chars() {
            key(
                &mut e,
                if ch == '\n' {
                    KeyCode::Enter
                } else {
                    KeyCode::Char(ch)
                },
            );
        }
        wait(&mut e, |e| e.help.signature.is_some());
        let first = e.help.signature.as_ref().unwrap().pages[0].active.unwrap();
        for ch in "'abc',".chars() {
            key(&mut e, KeyCode::Char(ch));
        }
        wait(&mut e, |e| e.help.signature.is_some());
        let second = e.help.signature.as_ref().unwrap().pages[0].active.unwrap();
        assert!(second.0 >= first.1);
        drop(e);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
