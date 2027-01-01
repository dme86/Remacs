//! Ex-style, line-oriented substitutions. Build changes before touching the
//! buffer so failed commands leave the text and both history stacks intact.
use super::*;
use regex::{NoExpand, RegexBuilder};

const USAGE: &str = "Usage: :s/old/new/g or :%s/old/new/g (flags: g i r)";

fn field(
    input: &mut std::str::Chars<'_>,
    delimiter: char,
    require_end: bool,
) -> Result<String, String> {
    let mut value = String::new();
    while let Some(c) = input.next() {
        if c == delimiter {
            return Ok(value);
        }
        if c == '\\' {
            let next = input.next().ok_or(USAGE)?;
            if next != delimiter && next != '\\' {
                value.push(c);
            }
            value.push(next);
        } else {
            value.push(c);
        }
    }
    if require_end {
        Err(USAGE.into())
    } else {
        Ok(value)
    }
}

impl Editor {
    // Leave named Lua commands such as :syntax and :split in the registry.
    pub(super) fn substitute(&mut self, command: &str) -> Option<String> {
        let (all, rest) = match command.strip_prefix("%s") {
            Some(rest) => (true, rest),
            None => (false, command.strip_prefix('s')?),
        };
        let mut input = rest.chars();
        let delimiter = input.next()?;
        if !matches!(delimiter, '/' | '#' | '|' | ':' | '@' | ';') {
            return None;
        }
        Some(
            self.replace_lines(all, input, delimiter)
                .unwrap_or_else(|error| error),
        )
    }

    fn replace_lines(
        &mut self,
        all: bool,
        mut input: std::str::Chars<'_>,
        delimiter: char,
    ) -> Result<String, String> {
        let search = field(&mut input, delimiter, true)?;
        let replacement = field(&mut input, delimiter, false)?;
        let flags = input.as_str();
        if !flags.chars().all(|c| matches!(c, 'g' | 'i' | 'r')) {
            return Err(USAGE.into());
        }
        let regex = flags.contains('r');
        let pattern = if search.is_empty() {
            let last = self.last_search.as_ref().ok_or("No previous search")?;
            regex::escape(&last.chars.iter().collect::<String>())
        } else if regex {
            search
        } else {
            regex::escape(&search)
        };
        let re = RegexBuilder::new(&pattern)
            .case_insensitive(flags.contains('i'))
            .build()
            .map_err(|err| format!("Invalid pattern: {err}").replace('\n', " "))?;
        let limit = if flags.contains('g') { 0 } else { 1 };
        let rows = if all {
            0..self.doc.lines.len()
        } else {
            self.doc.row..self.doc.row + 1
        };
        let mut edits = Vec::new();
        let mut matches = 0;
        for row in rows {
            let line: String = self.doc.lines[row].iter().collect();
            let Some(first) = re.find(&line) else {
                continue;
            };
            let output = if regex {
                re.replacen(&line, limit, replacement.as_str())
            } else {
                re.replacen(&line, limit, NoExpand(&replacement))
            };
            if output == line {
                continue;
            }
            matches += if limit == 0 {
                re.find_iter(&line).count()
            } else {
                1
            };
            edits.push((
                row,
                line[..first.start()].chars().count(),
                output.chars().collect::<Vec<_>>(),
            ));
        }
        let Some(&(first_row, col, _)) = edits.first() else {
            return Ok("No changes".into());
        };
        let changed = edits.len();
        self.remember();
        for (row, _, text) in edits {
            self.doc.record_rows(row, 1, 1);
            self.doc.lines[row] = text;
        }
        self.doc.row = first_row;
        self.doc.col = col.min(self.doc.line().len().saturating_sub(1));
        self.doc.dirty = true;
        self.doc.invalidate_syntax_from(first_row);
        self.search_highlight = false;
        self.dismiss_completion();
        Ok(format!(
            "{matches} substitutions on {changed} lines (u to undo)"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_and_global_changes_are_independent_undo_units() {
        let mut e = Editor::new(Document::from_text("🙂a.b a.b\r\nA.B axb\r\n"));
        e.command("s/a.b/$1/");
        assert_eq!(e.doc.lsp_text(), "🙂$1 a.b\r\nA.B axb\r\n");
        assert_eq!(e.doc.col, 1);
        e.command("%s#a.b#/x/y#gi");
        assert_eq!(e.doc.lsp_text(), "🙂$1 /x/y\r\n/x/y axb\r\n");
        assert_eq!(e.doc.revision, 2);
        e.undo();
        assert_eq!(e.doc.lsp_text(), "🙂$1 a.b\r\nA.B axb\r\n");
        e.redo();
        assert!(e.doc.lsp_text().contains("/x/y"));
    }
    #[test]
    fn escaped_delimiter_deletion_captures_and_previous_search() {
        let mut e = Editor::new(Document::from_text("a/b a/b\nfoo123 foo456"));
        e.command(r"s/a\/b//g");
        assert_eq!(e.doc.lsp_text(), " \nfoo123 foo456");
        e.command(r"%s/foo(\d+)/item-$1/gr");
        assert_eq!(e.doc.lsp_text(), " \nitem-123 item-456");
        e.command("search_forward");
        e.pasted("item-");
        e.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), 10);
        e.command("s//id:/g");
        assert_eq!(e.doc.lsp_text(), " \nid:123 id:456");
    }
    #[test]
    fn invalid_or_empty_substitutions_preserve_history() {
        let mut e = Editor::new(Document::from_text("keep"));
        for cmd in [
            "s/bad",
            "s//y/",
            "%s/(/x/r",
            "s/keep/bad/z",
            "s/keep/keep/",
            "s/x/y/",
        ] {
            e.command(cmd);
            assert!(!e.doc.dirty && e.doc.history.undo.is_empty());
            assert_eq!(e.doc.lsp_text(), "keep");
        }
    }
}
