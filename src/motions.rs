//! Directional boundary search over character offsets. No flattened buffer.
use crate::document::Document;

#[derive(Clone, Copy)]
pub enum Motion {
    Word { big: bool, end: bool, forward: bool },
    Sentence(bool),
    Paragraph(bool),
}

impl Motion {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "sentence_forward" | "sentence_backward" => Self::Sentence(name.ends_with("forward")),
            "paragraph_forward" | "paragraph_backward" => {
                Self::Paragraph(name.ends_with("forward"))
            }
            "word_forward" | "word_backward" | "word_end" | "word_previous_end"
            | "WORD_forward" | "WORD_backward" | "WORD_end" | "WORD_previous_end" => Self::Word {
                big: name.starts_with('W'),
                end: name.ends_with("end"),
                forward: matches!(
                    name,
                    "word_forward" | "WORD_forward" | "word_end" | "WORD_end"
                ),
            },
            _ => return None,
        })
    }
}

fn class(ch: char, big: bool) -> u8 {
    if ch.is_whitespace() {
        0
    } else if big || ch.is_alphanumeric() || ch == '_' {
        1
    } else {
        2
    }
}

fn sentence_start(lines: &[Vec<char>], row: usize, col: usize) -> bool {
    let line = &lines[row];
    if line.is_empty() {
        return row == 0 || !lines[row - 1].is_empty();
    }
    if line[col].is_whitespace() || (col > 0 && !line[col - 1].is_whitespace()) {
        return false;
    }
    let before = if let Some(i) = line[..col].iter().rposition(|c| !c.is_whitespace()) {
        &line[..=i]
    } else {
        if row == 0 || lines[row - 1].is_empty() {
            return true;
        }
        &lines[row - 1][..]
    };
    matches!(
        before
            .iter()
            .rev()
            .skip_while(|c| c.is_whitespace())
            .find(|c| !matches!(c, ')' | ']' | '"' | '\'' | '”' | '»')),
        Some('.' | '!' | '?')
    )
}

impl Document {
    pub fn navigate(&mut self, motion: Motion, count: usize) {
        let forward = match motion {
            Motion::Word { forward, .. }
            | Motion::Sentence(forward)
            | Motion::Paragraph(forward) => forward,
        };
        let mut left = count;
        while left > 0 {
            if forward {
                if !matches!(motion, Motion::Paragraph(_)) && self.col + 1 < self.line().len() {
                    self.col += 1;
                } else if self.row + 1 < self.lines.len() {
                    self.row += 1;
                    self.col = 0;
                } else {
                    self.col = self.line().len().saturating_sub(1);
                    break;
                }
            } else if !matches!(motion, Motion::Paragraph(_)) && self.col > 0 {
                self.col -= 1;
            } else if self.row > 0 {
                self.row -= 1;
                self.col = self.line().len().saturating_sub(1);
            } else {
                self.col = 0;
                break;
            }
            let line = self.line();
            let boundary = match motion {
                Motion::Word { big, end, .. } if !line.is_empty() => {
                    let current = class(line[self.col], big);
                    let neighbor = if end {
                        line.get(self.col + 1)
                    } else {
                        self.col.checked_sub(1).map(|i| &line[i])
                    };
                    current != 0 && neighbor.is_none_or(|&c| class(c, big) != current)
                }
                Motion::Word { end, .. } => !end || !forward,
                Motion::Sentence(_) => sentence_start(&self.lines, self.row, self.col),
                Motion::Paragraph(_) => {
                    line.is_empty() && (self.row == 0 || !self.lines[self.row - 1].is_empty())
                }
            };
            if boundary {
                left -= 1;
            }
        }
    }
}
