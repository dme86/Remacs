//! Per-document inverse line edits. Patch coordinates refer to the document
//! immediately after that edit, so replay walks a group in reverse order.
use crate::{document::Document, MAX_UNDO, MAX_UNDO_BYTES};
use std::mem::size_of;

#[derive(Default)]
pub struct History {
    pub(crate) undo: Vec<Change>,
    pub(crate) redo: Vec<Change>,
    recording: bool,
}

pub(crate) struct Change {
    cursor: (usize, usize),
    patches: Vec<Patch>,
    bytes: usize,
}

struct Patch {
    start: usize,
    count: usize,
    previous: Vec<Vec<char>>,
}

impl Change {
    fn new(cursor: (usize, usize)) -> Self {
        Self {
            cursor,
            patches: Vec::new(),
            bytes: size_of::<Self>(),
        }
    }

    fn push(&mut self, start: usize, count: usize, previous: Vec<Vec<char>>) {
        self.bytes += size_of::<Patch>()
            + previous.capacity() * size_of::<Vec<char>>()
            + previous
                .iter()
                .map(|line| line.capacity() * size_of::<char>())
                .sum::<usize>();
        self.patches.push(Patch {
            start,
            count,
            previous,
        });
    }

    fn invert(self, doc: &mut Document) -> Self {
        let mut inverse = Self::new((doc.row, doc.col));
        let mut first = doc.lines.len();
        for patch in self.patches.into_iter().rev() {
            first = first.min(patch.start);
            let count = patch.previous.len();
            let removed = doc
                .lines
                .splice(patch.start..patch.start + patch.count, patch.previous)
                .collect();
            inverse.push(patch.start, count, removed);
        }
        doc.row = self.cursor.0.min(doc.lines.len() - 1);
        doc.col = self.cursor.1.min(doc.line().len());
        doc.dirty = true;
        doc.invalidate_syntax_from(first.min(doc.lines.len() - 1));
        inverse
    }
}

impl History {
    pub(crate) fn retained_bytes(&self) -> usize {
        self.undo.iter().chain(&self.redo).map(|c| c.bytes).sum()
    }

    // Drop the farthest entries first. Keep the latest operation reversible
    // even if that single edit exceeds the byte limit.
    fn trim(&mut self, keep_undo: bool) {
        let mut bytes = self.retained_bytes();
        while self.undo.len() + self.redo.len() > 1
            && (bytes > MAX_UNDO_BYTES || self.undo.len() + self.redo.len() > MAX_UNDO)
        {
            let removed = if self.undo.len() > usize::from(keep_undo) {
                self.undo.remove(0)
            } else {
                self.redo.remove(0)
            };
            bytes -= removed.bytes;
        }
    }
}

impl Document {
    pub(crate) fn begin_change(&mut self) {
        self.history.redo.clear();
        self.history.undo.push(Change::new((self.row, self.col)));
        self.history.recording = true;
        self.history.trim(true);
    }

    /// Call immediately before changing old_count rows into new_count rows.
    pub(crate) fn record_rows(&mut self, start: usize, old_count: usize, new_count: usize) {
        if !self.history.recording {
            return;
        }
        let Some(change) = self.history.undo.last_mut() else {
            return;
        };
        // Repeated typing, line breaks and backspacing inside a freshly
        // edited region need only its original contents.
        if let Some(last) = change.patches.last_mut() {
            if start >= last.start && start + old_count <= last.start + last.count {
                last.count = last.count - old_count + new_count;
                return;
            }
        }
        change.push(
            start,
            new_count,
            self.lines[start..start + old_count].to_vec(),
        );
        self.history.trim(true);
    }

    pub(crate) fn replay(&mut self, undo: bool) -> bool {
        let change = if undo {
            self.history.undo.pop()
        } else {
            self.history.redo.pop()
        };
        let Some(change) = change else { return false };
        self.history.recording = false;
        let inverse = change.invert(self);
        if undo {
            self.history.redo.push(inverse);
        } else {
            self.history.undo.push(inverse);
        }
        self.history.trim(!undo);
        true
    }

    // Full-text APIs (workspace edits and Lua) often change only a few rows.
    pub(crate) fn record_replacement(&mut self, lines: &[Vec<char>]) {
        if lines.len() == self.lines.len() {
            let mut row = 0;
            while row < lines.len() {
                if self.lines[row] == lines[row] {
                    row += 1;
                    continue;
                }
                let first = row;
                while row < lines.len() && self.lines[row] != lines[row] {
                    row += 1;
                }
                self.record_rows(first, row - first, row - first);
            }
        } else {
            let first = self
                .lines
                .iter()
                .zip(lines)
                .take_while(|(a, b)| a == b)
                .count();
            let tail = self.lines[first..]
                .iter()
                .rev()
                .zip(lines[first..].iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            self.record_rows(
                first,
                self.lines.len() - first - tail,
                lines.len() - first - tail,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_on_a_large_buffer_retains_one_original_line() {
        let mut d = Document::empty();
        d.lines = vec![vec!['a'; 64]; 100_000];
        d.row = 50000;
        d.begin_change();
        for _ in 0..5000 {
            d.insert('ß');
        }
        assert_eq!(d.history.undo[0].patches.len(), 1);
        assert!(d.history.retained_bytes() < 1024);
        assert!(d.replay(true));
        assert_eq!(d.line().len(), 64);
        assert!(d.replay(false));
        assert_eq!(d.line().len(), 5064);
        assert!(d.replay(true));
        d.begin_change();
        d.insert('x');
        assert!(!d.replay(false));
    }

    #[test]
    fn grouped_edits_round_trip_text_and_cursor() {
        let mut d = Document::from_text("alpha\nβeta\ngamma");
        let state = |d: &Document| (d.lines.clone(), d.row, d.col);
        let mut states = vec![state(&d)];
        for i in 0..75 {
            d.begin_change();
            d.insert_text("Ω\n文");
            d.backspace();
            d.row = 0;
            d.col = 0;
            d.delete();
            if i % 7 == 3 {
                d.replace_lines(0..d.lines.len(), vec![]);
            }
            states.push(state(&d));
        }
        for expected in states.iter().rev().skip(1) {
            assert!(d.replay(true));
            assert_eq!(&state(&d), expected);
        }
        for expected in states.iter().skip(1) {
            assert!(d.replay(false));
            assert_eq!(&state(&d), expected);
        }
    }
}
