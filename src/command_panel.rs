//! Ranked command hints. Matching never changes the literal command line.
use super::*;

pub(super) fn hint(name: &str) -> String {
    let description = match name {
        "help" | "h" => "Search offline help · TOPIC",
        "context_help" => "Show actions for the cursor",
        "foldtoggle" => "Toggle enclosing function · za",
        "foldopen" => "Open function · zo",
        "foldclose" => "Close function · zc",
        "foldall" => "Fold all functions · zM",
        "unfoldall" => "Open all functions · zR",
        "org" => "Org outline · :help org",
        "agenda" | "org agenda" => "Search open tasks · today, week or all",
        "agenda today" => "Overdue and today",
        "agenda week" => "Overdue and the next seven days",
        "capture" | "org capture" => "Append a task to the Org inbox",
        "org-todo" | "org todo" => "Cycle task status",
        "org-deadline" | "org-schedule" | "org deadline" | "org schedule" => {
            "Set date · YYYY-MM-DD, today or tomorrow"
        }
        "plugins" => "Browse bundled and Git plugins",
        "plugins add" => "Install a trusted plugin · NAME REPO",
        "plugins check" => "Check Git plugins for updates",
        "plugins sync" => "Install missing plugins",
        "plugins update" => "Update Git plugins",
        "plugins install" => "Install a registered plugin",
        "plugins remove" => "Remove a registered plugin",
        "md" | "markdown" | "MarkdownPreview" => "Toggle Markdown preview",
        "md browser" => "Open live preview in a browser",
        "md images" => "Show image mode",
        "buffers" | "ls" | "buffer_picker" => "Switch open documents",
        "w" | "write" | "save" => "Save current file",
        "wa" | "wall" | "save_all" => "Save all named buffers",
        "q" | "quit" => "Quit Vimacs",
        "q!" => "Quit and discard unsaved changes",
        "wq" => "Save and quit",
        "e" | "edit" => "Open a file by path",
        "tree" => "Toggle the file tree",
        "find" => "Search project files",
        "mason" => "Manage language servers",
        "diagnostics" => "List errors and warnings",
        "signature" => "Show function parameters",
        "terminal" => "Toggle project shell",
        "terminal safe" => "Open plain /bin/sh without user startup files",
        "terminal default" => "Return to preferred shell",
        "leader" => "Show or change the leader key",
        "winmod" => "Set the window modifier",
        "bufferline" => "Toggle the open file strip",
        "bn" | "bnext" => "Next buffer",
        "bp" | "bprev" => "Previous buffer",
        "b#" => "Return to last buffer",
        "bd" => "Close saved buffer",
        "bd!" => "Discard and close buffer",
        "split" | "sp" => "Split below",
        "vsplit" | "vs" => "Split to the right",
        "close" => "Close this window",
        "swap" | "window_swap" => "Swap neighboring splits · Ctrl+W x",
        "zoom" => "Maximize split or restore layout",
        "only" => "Keep only this window",
        "wincmd" => "Move or resize a window",
        "reload" => "Reload configuration or module",
        "lua" => "Run Lua code",
        "luafile" => "Run a Lua file",
        "gitsigns" => "Show Git sign settings",
        "gitsigns head" => "Compare with the last commit",
        "gitsigns index" => "Compare with staged content",
        "gitsigns next" => "Jump to next Git change",
        "gitsigns prev" => "Jump to previous Git change",
        "gitsigns refresh" => "Read Git state again",
        "cursor" => "Show cursor blink settings",
        "cursor blink" => "Choose on, off or terminal",
        "cursor interval" => "Milliseconds per blink phase · 100–5000",
        "cursor timeout" => "Seconds until steady · 0 keeps blinking",
        "cursor reset" => "Restore continuous blinking",
        "numberstyle" => "Style the active line number",
        "numberstyle color" => "Set #RRGGBB or default",
        "numberstyle bold" => "Choose on or off",
        "numberstyle reset" => "Restore the line number style",
        "popup" => "Configure popup menus",
        "popup rows" => "Visible suggestions · 1–30",
        "popup commands" => "Command hints · 1–12 or off",
        "popup position" => "Choose completion placement",
        "popup docs" => "Show completion documentation",
        "popup kinds" => "Show symbol types",
        "popup trigger" => "Automatic threshold or manual",
        "popup finder" => "Position the file finder",
        "popup finder-rows" => "Visible files · 5–60",
        "popup preview" => "Show selected file contents",
        "popup reset" => "Restore popup defaults",
        _ if name.starts_with("popup ") => "Apply popup setting",
        _ if name.starts_with("md ") => "Change Markdown preview",
        _ => return name.replace(['_', '-'], " "),
    };
    description.into()
}

// Exact names, then prefixes, then ordered matches ranked by skipped letters.
pub(super) fn rank(name: &str, query: &str) -> Option<(u8, usize)> {
    let lower = name.to_lowercase();
    if lower == query {
        return Some((0, 0));
    }
    if lower.starts_with(query) {
        return Some((1, 0));
    }
    let mut chars = lower.chars();
    let mut cost = 0;
    for ch in query.chars() {
        cost += chars.position(|c| c == ch)?;
    }
    Some((2, cost))
}

impl Editor {
    pub(super) fn command_matches(&self, input: &str) -> Vec<&str> {
        let query = input.trim_start().to_lowercase();
        let mut results: Vec<_> = self
            .command_names
            .iter()
            .map(String::as_str)
            .filter(|s| s.contains(' ') == query.contains(' '))
            .filter_map(|s| Some((rank(s, &query)?, s)))
            .collect();
        results.sort_by_key(|r| r.0);
        results.into_iter().map(|(_, name)| name).collect()
    }

    pub(super) fn command_panel(
        &self,
        cols: u16,
        rows: u16,
    ) -> Option<(finder_ui::Rect, Vec<String>, Option<usize>)> {
        let Some(Prompt::Command(input)) = &self.prompt else {
            return None;
        };
        if cols < 16 || rows < 4 || self.popups.commands == 0 {
            return None;
        }
        let matches = self.command_matches(input);
        let count = matches
            .len()
            .min(self.popups.commands)
            .min(rows as usize - 3);
        if count == 0 {
            return None;
        }
        let start = self.command_choice.unwrap_or(0).saturating_sub(count - 1);
        let visible = &matches[start..start + count];
        let width = (cols as usize).min(62);
        let col = visible
            .iter()
            .map(|n| n.width())
            .max()
            .unwrap_or(0)
            .min(width / 2);
        let labels = visible
            .iter()
            .map(|name| {
                if name.width() > col || width < 27 {
                    return format!(":{name}");
                }
                format!(":{}  {}", fit_cells(name, col), hint(name))
            })
            .collect();
        let rect = finder_ui::Rect {
            x: 0,
            y: rows - count as u16 - 3,
            width,
            height: count + 2,
        };
        Some((rect, labels, self.command_choice.map(|i| i - start)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fuzzy_names_and_subcommands_rank_literal_matches_first() {
        let mut e = Editor::new(Document::empty());
        e.command("command_prompt");
        assert_eq!(e.command_matches("plg")[0], "plugins");
        assert_eq!(e.command_matches("MD img kt")[0], "md images kitty");
        assert_eq!(e.command_matches("q")[0], "q");
        assert!(e.command_matches("%s/a/b/g").is_empty());
        assert!(e.command_matches("42").is_empty());
    }
    #[test]
    fn popup_filters_above_prompt_and_restores_screen() {
        let mut e = Editor::new(Document::from_text(&"behind menu\n".repeat(22)));
        let mut terminal =
            vt100::Parser::new(18u16.try_into().unwrap(), 80u16.try_into().unwrap(), 0);
        let mut draw = |e: &mut Editor| {
            let mut out = Vec::new();
            e.draw_at(&mut out, 80, 18).unwrap();
            terminal.process(&out);
            terminal.screen().contents()
        };
        let before = draw(&mut e);
        let key = |e: &mut Editor, code| e.key(KeyEvent::new(code, KeyModifiers::NONE), 16);
        key(&mut e, KeyCode::Char(':'));
        let panel = draw(&mut e);
        assert!(panel.contains("Commands") && panel.contains("Search offline"));
        assert_eq!(panel.lines().last().map(str::trim_end), Some(":"));
        for c in "plg".chars() {
            key(&mut e, KeyCode::Char(c));
        }
        let single = draw(&mut e);
        assert!(single.contains(":plugins") && !single.contains("Search offline"));
        assert_eq!(single.lines().last().map(str::trim_end), Some(":plg"));
        key(&mut e, KeyCode::Tab);
        assert_eq!(
            draw(&mut e).lines().last().map(str::trim_end),
            Some(":plugins")
        );
        key(&mut e, KeyCode::Esc);
        let after = draw(&mut e);
        assert!(before.lines().take(17).eq(after.lines().take(17)));
    }
}
