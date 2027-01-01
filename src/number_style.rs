//! Cursor line number styling shared by all windows.
use super::*;
use crossterm::style::{Attribute, SetAttribute};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct NumberStyle {
    rgb: [u8; 3],
    bold: bool,
}

impl Default for NumberStyle {
    fn default() -> Self {
        Self {
            rgb: [223, 211, 255],
            bold: false,
        }
    }
}

pub(super) fn parse_rgb(value: &str) -> Option<[u8; 3]> {
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

impl Editor {
    pub(super) fn number_style_command(&mut self, args: &str) {
        let old = self.number_style;
        let words = args.split_whitespace().collect::<Vec<_>>();
        match words.as_slice() {
            [] => {}
            ["reset"] => self.number_style = NumberStyle::default(),
            ["bold", "on"] => self.number_style.bold = true,
            ["bold", "off"] => self.number_style.bold = false,
            ["color", "default"] => self.number_style.rgb = NumberStyle::default().rgb,
            ["color", color] => {
                let Some(rgb) = parse_rgb(color) else {
                    self.message = "Use :numberstyle color #RRGGBB or default".into();
                    return;
                };
                self.number_style.rgb = rgb;
            }
            _ => {
                self.message = "Use :numberstyle bold on/off | color #RRGGBB | reset".into();
                return;
            }
        }
        if old != self.number_style {
            self.screen.lines.fill_with(|| None);
            self.screen.window_render.invalidate_all();
        }
        let [r, g, b] = self.number_style.rgb;
        let weight = if self.number_style.bold { "on" } else { "off" };
        self.message = format!("Active line number · #{r:02X}{g:02X}{b:02X} · bold {weight}");
    }
}

impl NumberStyle {
    pub(super) fn paint(
        self,
        out: &mut impl Write,
        number: &str,
        active: bool,
        diagnostic: Option<Color>,
    ) -> io::Result<()> {
        queue!(out, SetBackgroundColor(GUTTER_BG))?;
        if !active {
            return queue!(
                out,
                SetForegroundColor(diagnostic.unwrap_or(GUTTER_FG)),
                Print(number),
                ResetColor
            );
        }
        let [r, g, b] = self.rgb;
        let weight = if self.bold {
            Attribute::Bold
        } else {
            Attribute::NormalIntensity
        };
        queue!(
            out,
            SetForegroundColor(Color::Rgb { r, g, b }),
            SetAttribute(weight)
        )?;
        if let Some(color) = diagnostic {
            // The final two ASCII cells are reserved for the diagnostic marker.
            let (digits, marker) = number.split_at(number.len().saturating_sub(2));
            queue!(
                out,
                Print(digits),
                SetAttribute(Attribute::NormalIntensity),
                SetForegroundColor(color),
                Print(marker)
            )?;
        } else {
            queue!(out, Print(number))?;
        }
        queue!(out, SetAttribute(Attribute::NormalIntensity), ResetColor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_style_repaints_both_windows_and_resets_weight() {
        crossterm::style::force_color_output(true);
        let mut e = Editor::new(Document::from_text("alpha\nbeta"));
        assert!(e.window_split());
        let mut terminal =
            vt100::Parser::new(16u16.try_into().unwrap(), 100u16.try_into().unwrap(), 0);
        let mut draw = |e: &mut Editor| {
            let mut out = Vec::new();
            e.draw_at(&mut out, 100, 16).unwrap();
            terminal.process(&out);
            let screen = terminal.screen();
            (0..100)
                .filter_map(|x| screen.cell(0, x))
                .filter(|c| c.contents() == "1" || c.contents() == "a")
                .map(|c| (c.contents().to_string(), c.bold(), c.fgcolor()))
                .collect::<Vec<_>>()
        };
        draw(&mut e);
        e.command("numberstyle color #FE8a10");
        e.command("lua vimacs.commands.run('numberstyle', 'bold on')");
        let cells = draw(&mut e);
        assert_eq!(
            cells
                .iter()
                .filter(|(s, b, c)| s == "1" && *b && *c == vt100::Color::Rgb(254, 138, 16))
                .count(),
            2
        );
        assert!(cells.iter().all(|(s, b, _)| s != "a" || !*b));
        e.command("numberstyle color #xx1234");
        assert_eq!(e.number_style.rgb, [254, 138, 16]);
        e.command("numberstyle bold off");
        assert!(draw(&mut e).iter().all(|(_, bold, _)| !*bold));
        e.command("numberstyle reset");
        assert_eq!(e.number_style, NumberStyle::default());
    }

    #[test]
    fn diagnostics_keep_their_own_color() {
        crossterm::style::force_color_output(true);
        let mut out = Vec::new();
        NumberStyle {
            bold: true,
            ..Default::default()
        }
        .paint(&mut out, " 3E ", true, Some(Color::Red))
        .unwrap();
        let mut terminal =
            vt100::Parser::new(2u16.try_into().unwrap(), 10u16.try_into().unwrap(), 0);
        terminal.process(&out);
        let digit = terminal.screen().cell(0, 1).unwrap();
        let marker = terminal.screen().cell(0, 2).unwrap();
        assert!(digit.bold() && !marker.bold());
        assert_ne!(digit.fgcolor(), marker.fgcolor());
    }
}
