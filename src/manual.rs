//! Offline, read-only help. Construct the index only while the picker is open.
use super::*;

struct Topic {
    title: String,
    body: String,
    label: String,
    search: String,
}

struct Reading {
    topic: usize,
    query: String,
    selected: usize,
}

pub(super) struct Manual {
    topics: Vec<Topic>,
    reading: Option<Reading>,
}

impl Manual {
    fn new(editor: &Editor) -> Self {
        let leader = editor.lua.leader_label();
        let mut topics = Vec::new();
        let mut add = |title: &str, body: &str| {
            let body = body.replace("SPC ", &format!("{leader} "));
            topics.push(Topic {
                title: title.into(),
                label: title.to_lowercase(),
                search: body.to_lowercase(),
                body,
            });
        };
        for page in include_str!("topics.txt").trim().split("\n\n") {
            if let Some((title, body)) = page.split_once('\n') {
                add(title, body);
            }
        }
        // Keep the quick reference in sync with the website.
        for row in include_str!("../docs/keys.md")
            .split("### Leader")
            .next()
            .unwrap_or("")
            .lines()
        {
            if let Some((action, keys)) = row
                .strip_prefix("| ")
                .and_then(|s| s.strip_suffix(" |"))
                .and_then(|s| s.split_once(" | "))
            {
                if action != "Action" && action != "---" {
                    add(
                        &action.replace(['*', '`'], ""),
                        &keys.replace(['*', '`'], ""),
                    );
                }
            }
        }
        if let Ok(mut commands) = editor.lua.command_names() {
            let shortcuts = editor.lua.shortcuts().unwrap_or_default();
            commands.sort();
            for name in commands {
                if name.len() <= 128 && !name.chars().any(char::is_control) {
                    let mut body = command_panel::hint(&name);
                    if let Some(key) = shortcuts.get(&name) {
                        body.push_str("\nShortcut: ");
                        body.push_str(&code_tools::plain(key, 80));
                    }
                    add(&format!(":{name}"), &body);
                }
            }
        }
        Self {
            topics,
            reading: None,
        }
    }

    fn results(&self, query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        let mut ranked = Vec::new();
        for (i, t) in self.topics.iter().enumerate() {
            let score = if query.is_empty() || t.label == query {
                (0, 0)
            } else if t.label.starts_with(&query)
                || t.label.strip_prefix(':') == Some(query.as_str())
            {
                (1, 0)
            } else if t.label.contains(&query) {
                (2, 0)
            } else if t.search.contains(&query) {
                (3, 0)
            } else if let Some((_, cost)) = command_panel::rank(&t.title, &query) {
                (4, cost)
            } else {
                continue;
            };
            ranked.push((score, i));
        }
        ranked.sort_unstable();
        ranked.into_iter().map(|(_, i)| i).collect()
    }

    pub fn reading(&self) -> bool {
        self.reading.is_some()
    }

    pub fn view(&self, picker: &BufferPicker, width: usize) -> FinderView {
        let matches: Vec<String> = if let Some(page) = &self.reading {
            let t = &self.topics[page.topic];
            let query = picker.query.trim().to_lowercase();
            std::iter::once(t.title.as_str())
                .chain(t.body.lines())
                .filter(|s| s.to_lowercase().contains(&query))
                .flat_map(|line| wrap(line, width.saturating_sub(6).max(1)))
                .collect()
        } else {
            self.results(&picker.query)
                .into_iter()
                .map(|i| self.topics[i].title.clone())
                .collect()
        };
        FinderView {
            query: picker.query.clone(),
            selected: picker.selected.min(matches.len().saturating_sub(1)) + 1,
            total_matches: matches.len(),
            scanned: self.topics.len(),
            matches,
        }
    }

    pub fn preview(&self, title: &str, width: usize) -> Vec<String> {
        self.topics
            .iter()
            .find(|t| t.title == title)
            .map(|t| wrap(&t.body, width))
            .unwrap_or_default()
    }
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut current = String::new();
        for word in line.split_whitespace() {
            if !current.is_empty() && current.width() + 1 + word.width() > width {
                lines.push(std::mem::take(&mut current));
            }
            if !current.is_empty() {
                current.push(' ');
            }
            for c in word.chars() {
                if current.width() + c.width().unwrap_or(0) > width && !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                }
                current.push(c);
            }
        }
        lines.push(current);
    }
    lines
}

impl Editor {
    pub(super) fn open_manual(&mut self, query: &str) {
        self.dismiss_help();
        self.lsp.cancel_navigation();
        self.message.clear();
        self.buffer_picker = Some(BufferPicker {
            manual: Some(Manual::new(self)),
            query: code_tools::plain(query.trim(), 128),
            ..Default::default()
        });
    }

    pub(super) fn manual_key(&mut self, key: KeyEvent) -> bool {
        let Some(picker) = self.buffer_picker.as_mut() else {
            return false;
        };
        let Some(manual) = picker.manual.as_mut() else {
            return false;
        };
        match key.code {
            KeyCode::Esc | KeyCode::Left if manual.reading() => {
                let previous = manual.reading.take().unwrap();
                picker.query = previous.query;
                picker.selected = previous.selected;
            }
            KeyCode::Char('g') if key.modifiers == KeyModifiers::CONTROL => {
                self.buffer_picker = None
            }
            KeyCode::Enter | KeyCode::Right => {
                if !manual.reading() {
                    if let Some(&topic) = manual.results(&picker.query).get(picker.selected) {
                        manual.reading = Some(Reading {
                            topic,
                            query: std::mem::take(&mut picker.query),
                            selected: std::mem::take(&mut picker.selected),
                        });
                    }
                }
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn press(e: &mut Editor, code: KeyCode) {
        e.key(KeyEvent::new(code, KeyModifiers::NONE), 22);
    }
    fn type_text(e: &mut Editor, text: &str) {
        for c in text.chars() {
            press(e, KeyCode::Char(c));
        }
    }
    fn draw(e: &mut Editor, width: u16) -> String {
        let mut frame = Vec::new();
        e.draw_at(&mut frame, width, 24).unwrap();
        String::from_utf8(frame).unwrap()
    }
    #[test]
    fn help_search_read_back_and_close_preserve_the_editor() {
        let mut e = Editor::new(Document::from_text("keep this"));
        type_text(&mut e, ":help split");
        press(&mut e, KeyCode::Enter);
        let frame = draw(&mut e, 120);
        assert!(
            frame.contains("HELP · Topics") && frame.contains(":vsplit FILE"),
            "{frame}"
        );
        assert_eq!(e.buffer_picker_view().unwrap().matches[0], "Split");
        press(&mut e, KeyCode::Enter);
        assert!(draw(&mut e, 120).contains("HELP · Read"));
        type_text(&mut e, "missingxyz");
        let view = e.buffer_picker_view().unwrap();
        assert_eq!(view.total_matches, 0);
        e.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL), 22);
        e.pasted("Ctrl+W z");
        assert_eq!(e.buffer_picker_view().unwrap().total_matches, 1);
        press(&mut e, KeyCode::Esc);
        assert_eq!(e.buffer_picker_view().unwrap().query, "split");
        press(&mut e, KeyCode::Down);
        press(&mut e, KeyCode::Right);
        press(&mut e, KeyCode::Left);
        assert_eq!(e.buffer_picker_view().unwrap().selected, 2);
        press(&mut e, KeyCode::Esc);
        assert!(e.buffer_picker.is_none());
        assert_eq!(e.windows.len(), 1);
        assert_eq!(e.doc.lsp_text(), "keep this");
        assert!(!e.doc.dirty);
    }

    #[test]
    fn compact_help_handles_fuzzy_topics_leader_and_plugin_commands() {
        let mut e = Editor::new(Document::empty());
        e.command("leader ,");
        e.lua
            .eval("vimacs.commands.add('customdemo', function() error('must not run') end)")
            .unwrap();
        e.command("h wndw");
        assert_eq!(e.buffer_picker_view().unwrap().matches[0], "Window");
        assert!(draw(&mut e, 42).contains("HELP · Topics"));
        press(&mut e, KeyCode::Enter);
        assert!(draw(&mut e, 42).contains("HELP · Read"));
        e.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL), 22);
        assert!(e.buffer_picker.is_none());
        e.command("h");
        press(&mut e, KeyCode::Enter);
        assert!(e
            .buffer_picker_view()
            .unwrap()
            .matches
            .iter()
            .any(|s| s.contains(", f f")));
        e.command("help customdemo");
        assert_eq!(e.buffer_picker_view().unwrap().matches[0], ":customdemo");
        press(&mut e, KeyCode::Enter);
        assert!(e.buffer_picker.is_some() && e.message.is_empty());
    }
}
