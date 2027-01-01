//! Literal searches use the document's character coordinates. No flattened
//! copy of the buffer or list of matches is kept between keystrokes.
use super::*;

pub(super) struct Search {
    pub(super) query: String,
    backward: bool,
    count: usize,
    origin: Position,
    scroll: (usize, usize),
    found: bool,
}

impl Search {
    pub(super) fn label(&self) -> String {
        let prefix = if self.backward { '?' } else { '/' };
        let status = if self.found || self.query.is_empty() {
            ""
        } else {
            "  [no match]"
        };
        format!("{prefix}{}{status}", self.query)
    }

    pub(super) fn cursor(&self) -> usize {
        1 + self.query.width()
    }
}

pub(super) struct Pattern {
    pub(super) chars: Vec<char>,
    backward: bool,
}

// Split the cursor line by match *start* so overlapping matches are kept.
// Reverse the same circular iterator for ?, always visiting the cursor last.
fn find(doc: &Document, chars: &[char], backward: bool, count: usize) -> Option<Position> {
    if chars.is_empty() {
        return None;
    }
    let starts = |row: usize| {
        doc.lines[row]
            .windows(chars.len())
            .enumerate()
            .map(move |(col, slice)| (Position { row, col }, slice))
    };
    let cut = doc.col + usize::from(!backward);
    let matches = starts(doc.row)
        .skip(cut)
        .chain((doc.row + 1..doc.lines.len()).flat_map(starts))
        .chain((0..doc.row).flat_map(starts))
        .chain(starts(doc.row).take(cut))
        .filter_map(|(pos, slice)| (slice == chars).then_some(pos));
    if backward {
        nth_match(matches.rev(), count)
    } else {
        nth_match(matches, count)
    }
}

// Stop at the requested hit. Even an enormous count needs at most two passes.
fn nth_match(mut hits: impl Iterator<Item = Position> + Clone, count: usize) -> Option<Position> {
    let index = count.saturating_sub(1);
    let mut total = 0;
    for hit in hits.clone() {
        if total == index {
            return Some(hit);
        }
        total += 1;
    }
    if total == 0 {
        None
    } else {
        hits.nth(index % total)
    }
}

impl Editor {
    pub(super) fn start_search(&mut self, backward: bool, count: usize) {
        self.lsp.cancel_navigation();
        self.prompt = Some(Prompt::Search(Search {
            query: String::new(),
            backward,
            count,
            origin: Position {
                row: self.doc.row,
                col: self.doc.col,
            },
            scroll: (self.scroll_row, self.scroll_col),
            found: false,
        }));
    }

    pub(super) fn restore_search_origin(&mut self, search: &Search) {
        (self.doc.row, self.doc.col) = (search.origin.row, search.origin.col);
        (self.scroll_row, self.scroll_col) = search.scroll;
    }

    pub(super) fn preview_search(&mut self, mut search: Search) {
        self.restore_search_origin(&search);
        let chars: Vec<_> = search.query.chars().collect();
        let hit = find(&self.doc, &chars, search.backward, search.count);
        search.found = hit.is_some();
        if let Some(pos) = hit {
            (self.doc.row, self.doc.col) = (pos.row, pos.col);
        }
        self.prompt = Some(Prompt::Search(search));
    }

    pub(super) fn search_key(&mut self, mut search: Search, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Enter => {
                self.restore_search_origin(&search);
                if search.query.is_empty() {
                    if let Some(pattern) = &mut self.last_search {
                        pattern.backward = search.backward;
                    }
                } else {
                    self.last_search = Some(Pattern {
                        chars: search.query.chars().collect(),
                        backward: search.backward,
                    });
                }
                self.repeat_search(false, search.count);
            }
            KeyCode::Backspace => {
                search.query.pop();
                self.preview_search(search);
            }
            KeyCode::Char(c)
                if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) && !c.is_control() =>
            {
                search.query.push(c);
                self.preview_search(search);
            }
            _ => self.prompt = Some(Prompt::Search(search)),
        }
    }

    pub(super) fn repeat_search(&mut self, opposite: bool, count: usize) {
        let Some(pattern) = &self.last_search else {
            self.message = "No previous search".into();
            return;
        };
        let backward = pattern.backward ^ opposite;
        let prefix = if backward { '?' } else { '/' };
        let query: String = pattern.chars.iter().collect();
        let Some(hit) = find(&self.doc, &pattern.chars, backward, count) else {
            self.message = format!("Pattern not found: {query}");
            self.search_highlight = false;
            return;
        };
        if (self.doc.row, self.doc.col) != (hit.row, hit.col) {
            self.record_current_jump();
        }
        (self.doc.row, self.doc.col) = (hit.row, hit.col);
        self.search_highlight = true;
        self.message = format!("{prefix}{query}");
    }

    pub(super) fn search_columns(&self) -> Option<(usize, usize)> {
        let col = self.doc.col;
        let len = match &self.prompt {
            Some(Prompt::Search(search)) => {
                if !search.found {
                    return None;
                }
                search.query.chars().count()
            }
            _ if self.search_highlight && self.mode == Mode::Normal => {
                let pattern = &self.last_search.as_ref()?.chars;
                if !self.doc.line()[col..].starts_with(pattern) {
                    return None;
                }
                pattern.len()
            }
            _ => return None,
        };
        Some((col, col + len))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_keys(editor: &mut Editor, keys: &str) {
        for c in keys.chars() {
            let code = match c {
                '\n' => KeyCode::Enter,
                '\x1b' => KeyCode::Esc,
                '\x08' => KeyCode::Backspace,
                _ => KeyCode::Char(c),
            };
            editor.key(KeyEvent::new(code, KeyModifiers::NONE), 8);
        }
    }

    #[test]
    fn search_wraps_in_both_directions_and_counts_overlaps() {
        let doc = Document::from_text("aaa\n\naa");
        let needle = ['a', 'a'];
        let positions = [
            Position { row: 0, col: 1 },
            Position { row: 2, col: 0 },
            Position { row: 0, col: 0 },
        ];
        for count in [1, 2, 3, 4, 5, usize::MAX] {
            let index = (count - 1) % 3;
            assert_eq!(find(&doc, &needle, false, count), Some(positions[index]));
            assert_eq!(
                find(&doc, &needle, true, count),
                Some(positions[[1, 0, 2][index]])
            );
        }
        assert_eq!(find(&doc, &[], true, 1), None);
        assert_eq!(find(&doc, &['A'], false, 1), None);
    }

    #[test]
    fn backward_search_preserves_direction_and_empty_query_reuses_pattern() {
        let mut editor = Editor::new(Document::from_text("xy xy xy"));
        type_keys(&mut editor, "?xy\n");
        assert_eq!(editor.doc.col, 6);
        type_keys(&mut editor, "n");
        assert_eq!(editor.doc.col, 3);
        type_keys(&mut editor, "N");
        assert_eq!(editor.doc.col, 6);
        type_keys(&mut editor, "2n");
        assert_eq!(editor.doc.col, 0);
        type_keys(&mut editor, "/\n");
        assert_eq!(editor.doc.col, 3);
        type_keys(&mut editor, "n");
        assert_eq!(editor.doc.col, 6);
        assert!(editor.doc.history.undo.is_empty() && !editor.doc.dirty);
    }

    #[test]
    fn preview_scrolls_without_mutating_text_or_jump_history_and_cancel_restores_view() {
        let mut editor = Editor::new(Document::from_text(&format!(
            "abc\n{}界.λ",
            "\n".repeat(20)
        )));
        editor.doc.path = Some("search.txt".into());
        editor.doc.col = 1;
        type_keys(&mut editor, "/");
        editor.pasted("界.λ\r\n:q!");
        assert_eq!((editor.doc.row, editor.doc.col), (21, 0));
        assert_eq!(editor.search_columns(), Some((0, 3)));
        let mut output = Vec::new();
        editor.draw_at(&mut output, 40, 8).unwrap();
        assert!(editor.scroll_row > 0);
        assert!(String::from_utf8(output).unwrap().contains("/界.λ"));
        assert!(editor.jumps.entries().is_empty());
        type_keys(&mut editor, "\x1b");
        assert_eq!(
            (editor.doc.row, editor.doc.col, editor.scroll_row),
            (0, 1, 0)
        );
        assert!(editor.search_columns().is_none());
        assert_eq!(editor.doc.revision, 0);
        type_keys(&mut editor, "/界.λ\n");
        assert_eq!(editor.jumps.entries().len(), 1);
        assert_eq!(editor.search_columns(), Some((0, 3)));
        editor.key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL), 8);
        assert_eq!((editor.doc.row, editor.doc.col), (0, 1));
    }

    #[test]
    fn failed_preview_restores_origin_and_backspace_recomputes_match() {
        let mut editor = Editor::new(Document::from_text("é 界* 界*"));
        type_keys(&mut editor, "n");
        assert!(editor.message.contains("No previous"));
        type_keys(&mut editor, "/界*x");
        assert_eq!(editor.doc.col, 0);
        assert!(
            matches!(&editor.prompt, Some(Prompt::Search(s)) if s.label().contains("no match"))
        );
        type_keys(&mut editor, "\x08\n");
        assert_eq!(editor.search_columns(), Some((2, 4)));
        type_keys(&mut editor, "?é");
        editor.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL), 8);
        assert_eq!(editor.doc.col, 2);
        type_keys(&mut editor, "n");
        assert_eq!(editor.doc.col, 5);
        type_keys(&mut editor, "/missing\n");
        assert_eq!(editor.doc.col, 5);
        assert!(editor.message.contains("not found"));
        assert!(editor.search_columns().is_none());
    }
}
