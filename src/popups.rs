//! Preferences for transient views. Geometry always remains inside the terminal.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Position {
    #[default]
    Auto,
    Above,
    Below,
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub commands: usize,
    pub rows: usize,
    pub position: Position,
    pub docs: bool,
    pub kinds: bool,
    pub trigger: usize,
    pub preview: bool,
    pub finder_rows: usize,
    pub anchor: &'static str,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            commands: 6,
            rows: 10,
            position: Position::Auto,
            docs: true,
            kinds: true,
            trigger: 1,
            preview: true,
            finder_rows: 24,
            anchor: "center",
        }
    }
}

pub const OPTIONS: &[(&str, &str)] = &[
    (
        "popup",
        "commands rows position docs kinds trigger preview finder-rows finder reset",
    ),
    ("popup commands", "3 6 8 12 off"),
    ("popup rows", "5 8 10 15 20"),
    ("popup position", "auto above below"),
    ("popup docs", "on off"),
    ("popup kinds", "on off"),
    ("popup trigger", "1 2 3 manual"),
    ("popup preview", "on off"),
    ("popup finder-rows", "6 12 18 24 32"),
    ("popup finder", "top center bottom"),
];

impl Settings {
    pub fn configure(&mut self, args: &str) -> String {
        let parts: Vec<_> = args.split_whitespace().collect();
        match parts.as_slice() {
            [] => {}
            ["commands", "off"] => self.commands = 0,
            ["commands", n] => match n.parse() {
                Ok(n @ 1..=12) => self.commands = n,
                _ => return "Use :popup commands 1–12 or off".into(),
            },
            ["reset"] => *self = Self::default(),
            ["rows", n] => match n.parse() {
                Ok(n @ 1..=30) => self.rows = n,
                _ => return "Use :popup rows 1–30".into(),
            },
            ["finder-rows", n] => match n.parse() {
                Ok(n @ 5..=60) => self.finder_rows = n,
                _ => return "Use :popup finder-rows 5–60".into(),
            },
            ["trigger", "manual"] => self.trigger = 0,
            ["trigger", n] => match n.parse() {
                Ok(n @ 1..=8) => self.trigger = n,
                _ => return "Use :popup trigger 1–8 or manual".into(),
            },
            ["position", "above"] => self.position = Position::Above,
            ["position", "below"] => self.position = Position::Below,
            ["position", "auto"] => self.position = Position::Auto,
            ["finder", "top"] => self.anchor = "top",
            ["finder", "center"] => self.anchor = "center",
            ["finder", "bottom"] => self.anchor = "bottom",
            [key, value @ ("on" | "off")] if matches!(*key, "docs" | "preview" | "kinds") => {
                let enabled = *value == "on";
                match *key {
                    "docs" => self.docs = enabled,
                    "preview" => self.preview = enabled,
                    _ => self.kinds = enabled,
                }
            }
            _ => return format!("Use :popup {}", OPTIONS[0].1),
        }
        let flag = |b| if b { "on" } else { "off" };
        let trigger = if self.trigger == 0 {
            "manual".into()
        } else {
            self.trigger.to_string()
        };
        format!(
            "{} rows {:?} · docs {} · kinds {} · trigger {} · finder {} {} · preview {} · : {}",
            self.rows,
            self.position,
            flag(self.docs),
            flag(self.kinds),
            trigger,
            self.anchor,
            self.finder_rows,
            flag(self.preview),
            self.commands
        )
    }

    pub fn finder_rect(self, cols: u16, height: usize) -> Option<finder_ui::Rect> {
        let mut r = finder_rect_for(cols, height)?;
        let w = cols as usize;
        r.width = (w * 9 / 10).clamp(42, 180).min(w);
        r.x = ((w - r.width) / 2) as u16;
        r.height = (height * 4 / 5)
            .max(10)
            .min(self.finder_rows + 5)
            .min(height);
        let spare = height - r.height;
        r.y = match self.anchor {
            "top" => 0,
            "bottom" => spare,
            _ => spare / 2,
        } as u16;
        Some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editor_commands_and_saved_settings_use_the_same_options() {
        let mut e = Editor::new(Document::from_text(""));
        e.command("popup rows 4");
        e.command("popup position above");
        e.command("popup preview off");
        e.command("popup finder bottom");
        e.command("popup finder-rows 6");
        e.command("lua vimacs.commands.run('popup','docs off')");
        assert_eq!(e.popups.rows, 4);
        assert!(!e.popups.docs && !e.popups.preview);
        let f = e.popups.finder_rect(120, 40).unwrap();
        assert_eq!((f.y, f.height), (29, 11));
        let labels = vec!["abc".into(); 20];
        let menu = |y| completion_ui::configured_rect(80, 24, (6, y), &labels, e.popups).unwrap();
        assert_eq!((menu(10).y, menu(10).height), (4, 6));
        assert_eq!(menu(0).y, 1);
        e.command("popup rows 0");
        assert_eq!(e.popups.rows, 4);
        e.command("popup reset");
        assert_eq!(e.popups.rows, 10);
        assert!(e.popups.docs && e.popups.preview);
    }
}
