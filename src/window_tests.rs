//! Behavioral checks for shared buffers and independent window views.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = env::temp_dir().join(format!(
            "vimacs-window-tests-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn editor(text: &str) -> Editor {
    let mut editor = Editor::new(Document::from_text(text));
    // A deterministic terminal geometry, independent of the test runner's TTY.
    editor.screen.size = Some((160, 30));
    editor
}

#[test]
fn same_buffer_windows_keep_independent_cursor_and_viewport_without_copying_buffer() {
    let text = (0..100)
        .map(|line| format!("line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut editor = editor(&text);
    editor.doc.row = 70;
    editor.doc.col = 2;
    editor.scroll_row = 65;
    editor.scroll_col = 1;
    let left = editor.windows[0].id;
    assert!(editor.window_split());
    let right = editor.active_window_id();
    assert_ne!(left, right);
    assert_eq!(
        editor.slots.len(),
        1,
        "splits must reference the existing buffer"
    );
    assert_eq!(editor.windows[0].buffer_id, editor.windows[1].buffer_id);

    editor.doc.row = 5;
    editor.doc.col = 1;
    editor.scroll_row = 3;
    editor.scroll_col = 0;
    assert!(editor.window_focus(left));
    assert_eq!(
        (
            editor.doc.row,
            editor.doc.col,
            editor.scroll_row,
            editor.scroll_col
        ),
        (70, 2, 65, 1)
    );
    assert!(editor.window_focus(right));
    assert_eq!(
        (
            editor.doc.row,
            editor.doc.col,
            editor.scroll_row,
            editor.scroll_col
        ),
        (5, 1, 3, 0)
    );
}

#[test]
fn editing_and_undo_are_shared_between_views_of_the_same_buffer() {
    let mut editor = editor("abc\ndef");
    let left = editor.active_window_id();
    assert!(editor.window_split());
    let right = editor.active_window_id();
    editor.doc.row = 1;
    editor.doc.col = 1;
    editor.command("lua vimacs.buffer.insert(vimacs.buffer.current(), 'X')");
    assert_eq!(editor.doc.lsp_text(), "abc\ndXef");
    assert!(editor.doc.dirty);
    assert!(editor.window_focus(left));
    assert_eq!(editor.doc.lsp_text(), "abc\ndXef");
    editor.command("undo");
    assert_eq!(editor.doc.lsp_text(), "abc\ndef");
    assert!(editor.window_focus(right));
    assert_eq!(editor.doc.lsp_text(), "abc\ndef");
    editor.command("redo");
    assert_eq!(editor.doc.lsp_text(), "abc\ndXef");
    assert_eq!(editor.slots.len(), 1);
}

#[test]
fn opening_another_file_changes_only_the_focused_window() {
    let project = Project::new();
    let one = project.file("one.txt", "one\nsecond");
    let two = project.file("two.txt", "two");
    let mut editor = Editor::new(Document::open(one.clone()).unwrap());
    editor.screen.size = Some((160, 30));
    let left = editor.active_window_id();
    let first_buffer = editor.buffer_ids[editor.active_slot];
    assert!(editor.window_split());
    let right = editor.active_window_id();
    editor.open(two.to_string_lossy().into_owned());
    let second_buffer = editor.buffer_ids[editor.active_slot];
    assert_ne!(first_buffer, second_buffer);
    assert_eq!(editor.windows[0].buffer_id, first_buffer);
    assert_eq!(editor.windows[1].buffer_id, second_buffer);
    assert!(editor.window_focus(left));
    assert_eq!(editor.doc.path, Some(one));
    assert!(editor.window_focus(right));
    assert_eq!(editor.doc.path, Some(two));
}

#[test]
fn closing_dirty_window_keeps_buffer_text_and_undo_history_available() {
    let project = Project::new();
    let one = project.file("one.txt", "one");
    let two = project.file("two.txt", "two");
    let mut editor = Editor::new(Document::open(one).unwrap());
    editor.screen.size = Some((160, 30));
    assert!(editor.window_split());
    editor.open(two.to_string_lossy().into_owned());
    editor.command("lua vimacs.buffer.insert(vimacs.buffer.current(), 'X')");
    let edited_buffer = editor.buffer_ids[editor.active_slot];
    assert!(editor.window_close());
    assert_eq!(editor.windows.len(), 1);
    assert_eq!(
        editor.slots.len(),
        2,
        "closing a pane must not kill its buffer"
    );
    let index = editor
        .buffer_ids
        .iter()
        .position(|id| *id == edited_buffer)
        .unwrap();
    editor.switch_buffer(index);
    assert_eq!(editor.doc.lsp_text(), "Xtwo");
    assert!(editor.doc.dirty);
    editor.command("undo");
    assert_eq!(editor.doc.lsp_text(), "two");
    assert!(
        editor.doc.dirty,
        "undo keeps the existing conservative dirty semantics"
    );
}

#[test]
fn killing_a_buffer_repairs_every_window_that_displayed_it() {
    let project = Project::new();
    let one = project.file("one.txt", "one");
    let two = project.file("two.txt", "two");
    let mut editor = Editor::new(Document::open(one).unwrap());
    editor.screen.size = Some((160, 30));
    let retained = editor.buffer_ids[editor.active_slot];
    assert!(editor.window_split());
    editor.open(two.to_string_lossy().into_owned());
    let removed = editor.buffer_ids[editor.active_slot];
    assert!(editor.window_split());
    editor.close_buffer(false);
    assert!(!editor.buffer_ids.contains(&removed));
    assert_eq!(editor.windows.len(), 3);
    assert!(editor
        .windows
        .iter()
        .all(|window| window.buffer_id == retained));
    let ids = editor
        .windows
        .iter()
        .map(|window| window.id)
        .collect::<Vec<_>>();
    for id in ids {
        assert!(editor.window_focus(id));
        assert_eq!(editor.doc.lsp_text(), "one");
    }
}

#[test]
fn killing_the_last_buffer_replaces_its_identity_in_all_views() {
    let mut editor = editor("clean");
    let removed = editor.buffer_ids[0];
    assert!(editor.window_split());
    editor.close_buffer(false);
    let replacement = editor.buffer_ids[0];
    assert_ne!(removed, replacement);
    assert!(editor
        .windows
        .iter()
        .all(|window| window.buffer_id == replacement));
    let left = editor.windows[0].id;
    assert!(editor.window_focus(left));
    assert_eq!(editor.doc.lsp_text(), "");
}

#[test]
fn window_focus_clamps_cursor_after_shared_buffer_is_shortened() {
    let mut editor = editor("abcdef\nsecond\nthird\nfourth");
    editor.doc.row = 3;
    editor.doc.col = 5;
    editor.scroll_row = 3;
    let left = editor.active_window_id();
    assert!(editor.window_split());
    editor.command("lua vimacs.buffer.set_lines(vimacs.buffer.current(), {'x'})");
    assert!(
        editor
            .windows
            .iter()
            .all(|window| window.row == 0 && window.col <= 1),
        "view metadata must be valid before hooks or rendering inspect it"
    );
    assert!(editor.window_focus(left));
    assert_eq!(editor.doc.row, 0);
    assert!(editor.doc.col <= 1);
    assert_eq!(editor.scroll_row, 0);
    let mut output = Vec::new();
    editor.draw_at(&mut output, 80, 18).unwrap();
}

#[test]
fn narrow_terminal_temporarily_hides_views_without_removing_them() {
    let mut editor = editor("text");
    assert!(editor.window_split());
    assert!(editor.window_split());
    let active = editor.active_window_id();
    let ids = editor
        .windows
        .iter()
        .map(|window| window.id)
        .collect::<Vec<_>>();
    let narrow = editor.window_layout(12, 0);
    assert_eq!(narrow.len(), 1);
    assert_eq!(editor.windows[narrow[0].window].id, active);
    assert!(narrow[0].x + narrow[0].width <= 12);
    assert_eq!(
        editor
            .windows
            .iter()
            .map(|window| window.id)
            .collect::<Vec<_>>(),
        ids
    );
    let wide = editor.window_layout(160, 0);
    assert_eq!(wide.len(), 3);
}

#[test]
fn resizing_respects_minimum_width_and_preserves_total_columns() {
    let mut editor = editor("text");
    assert!(editor.window_split());
    let initial = editor.window_layout(160, 0);
    let focused = editor.active_window;
    let initial_width = initial
        .iter()
        .find(|rect| rect.window == focused)
        .unwrap()
        .width;
    editor.window_resize(8);
    let grown = editor.window_layout(160, 0);
    assert_eq!(
        grown
            .iter()
            .find(|rect| rect.window == focused)
            .unwrap()
            .width,
        initial_width + 8
    );
    editor.window_resize(isize::MAX);
    let maximal = editor.window_layout(160, 0);
    assert!(maximal
        .iter()
        .all(|rect| rect.width >= windows::MIN_WINDOW_WIDTH));
    assert_eq!(
        maximal.iter().map(|rect| rect.width).sum::<usize>() + 1,
        160
    );
    editor.window_resize(isize::MIN);
    let minimal = editor.window_layout(160, 0);
    assert_eq!(
        minimal
            .iter()
            .find(|rect| rect.window == focused)
            .unwrap()
            .width,
        windows::MIN_WINDOW_WIDTH
    );
    editor.window_equalize();
    let equal = editor.window_layout(160, 0);
    assert!(equal[0].width.abs_diff(equal[1].width) <= 1);
}

#[test]
fn closing_last_window_is_rejected_without_losing_unsaved_text() {
    let mut editor = editor("text");
    editor.command("lua vimacs.buffer.insert(vimacs.buffer.current(), 'X')");
    let window = editor.active_window_id();
    assert!(!editor.window_close());
    assert_eq!(editor.active_window_id(), window);
    assert_eq!(editor.windows.len(), 1);
    assert_eq!(editor.doc.lsp_text(), "Xtext");
    assert!(editor.doc.dirty);
    assert!(!editor.doc.history.undo.is_empty());
}

#[test]
fn closed_window_ids_are_not_reused() {
    let mut editor = editor("text");
    assert!(editor.window_split());
    let closed = editor.active_window_id();
    assert!(editor.window_close());
    assert!(editor.window_split());
    assert!(editor.active_window_id() > closed);
    assert!(!editor.window_focus(closed));
    assert_eq!(editor.windows.len(), 2);
}

#[test]
fn same_buffer_focus_discards_completion_selection_and_insert_group() {
    let mut editor = editor("text");
    editor.doc.path = Some(PathBuf::from("/tmp/vimacs-window-completion.rs"));
    let left = editor.active_window_id();
    assert!(editor.window_split());
    editor.mode = Mode::Insert;
    editor.insert_changed = true;
    let context = CompletionContext {
        origin: editor.doc.path.clone().unwrap(),
        revision: editor.doc.revision,
        cursor: (editor.doc.row, editor.doc.col),
    };
    editor.completion_pending = Some(PendingCompletion {
        context: context.clone(),
        since: Instant::now(),
        manual: true,
    });
    editor.completion_due = Some(Instant::now());
    editor.completion_menu = Some(CompletionMenu {
        context,
        encoding: lsp::Encoding::Utf16,
        items: Vec::new(),
        labels: Vec::new(),
        selected: 0,
        incomplete: false,
    });
    editor.hover_popup = Some("stale docs".into());
    assert!(editor.window_focus(left));
    assert_eq!(editor.mode, Mode::Normal);
    assert!(!editor.insert_changed);
    assert!(editor.completion_menu.is_none());
    assert!(editor.completion_pending.is_none());
    assert!(editor.completion_due.is_none());
    assert!(editor.hover_popup.is_none());
}

#[test]
fn refusing_split_in_narrow_terminal_leaves_model_and_text_intact() {
    let mut editor = editor("text");
    editor.screen.size = Some((40, 20));
    let initial = editor.active_window_id();
    assert!(!editor.window_split());
    assert_eq!(editor.active_window_id(), initial);
    assert_eq!(editor.windows.len(), 1);
    assert_eq!(editor.doc.lsp_text(), "text");
}

#[test]
fn window_prefixes_leave_the_focused_tree_without_closing_it() {
    let mut editor = editor("text");
    editor.toggle_tree();
    assert!(editor.tree.as_ref().unwrap().focused);
    editor.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL), 10);
    editor.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::NONE), 10);
    assert!(!editor.tree.as_ref().unwrap().focused);
    editor.tree.as_mut().unwrap().focus();
    editor.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL), 10);
    editor.key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE), 10);
    assert_eq!(editor.windows.len(), 2);
    assert!(editor.tree.as_ref().unwrap().visible);
    assert!(!editor.tree.as_ref().unwrap().focused);
    let right = editor.active_window_id();
    editor.tree.as_mut().unwrap().focus();
    editor.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL), 10);
    editor.key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE), 10);
    assert_ne!(editor.active_window_id(), right);
    assert!(!editor.tree.as_ref().unwrap().focused);
}

struct TabWindow {
    id: u64,
    path: PathBuf,
    row: usize,
    col: usize,
}

fn tab_windows(project: &Project, count: usize) -> (Editor, Vec<TabWindow>) {
    let first = project.file(
        "tab-0.txt",
        "first line\nsecond line\nthird line\nfourth line",
    );
    let mut editor = Editor::new(Document::open(first.clone()).unwrap());
    editor.screen.size = Some((160, 30));
    let mut views = Vec::new();
    for index in 0..count {
        let path = if index == 0 {
            first.clone()
        } else {
            assert!(editor.window_split());
            let path = project.file(
                &format!("tab-{index}.txt"),
                "another first\nanother second\nanother third\nanother fourth",
            );
            editor.open(path.to_string_lossy().into_owned());
            path
        };
        editor.doc.row = index;
        editor.doc.col = index + 1;
        views.push(TabWindow {
            id: editor.active_window_id(),
            path,
            row: index,
            col: index + 1,
        });
    }
    (editor, views)
}

fn assert_tab_window(editor: &Editor, view: &TabWindow) {
    assert_eq!(editor.active_window_id(), view.id);
    assert_eq!(editor.doc.path.as_ref(), Some(&view.path));
    assert_eq!((editor.doc.row, editor.doc.col), (view.row, view.col));
}

fn arm_tab_forward_history(editor: &mut Editor, target: &Path) {
    let origin = editor.current_location().unwrap();
    editor.jumps = JumpManager::memory_only();
    editor.jumps.remember(origin.clone()).unwrap();
    editor
        .jumps
        .remember(Location {
            path: path_identity(target),
            row: 2,
            col: 3,
        })
        .unwrap();
    assert_eq!(editor.jumps.back(None).unwrap(), Some(origin));
    assert!(editor.jumps.can_forward());
}

#[test]
fn tab_cycles_two_file_windows_and_restores_each_cursor() {
    let project = Project::new();
    let (mut editor, views) = tab_windows(&project, 2);
    assert!(editor.tree.is_none());
    assert_tab_window(&editor, &views[1]);
    for index in [0, 1, 0, 1] {
        editor.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), 10);
        assert_tab_window(&editor, &views[index]);
    }
    assert_eq!(editor.slots.len(), 2);
    assert!(editor
        .slots
        .iter()
        .flatten()
        .all(|buffer| !buffer.doc.dirty));
    assert!(!editor.doc.dirty);
}

#[test]
fn plain_tab_wraps_across_three_windows_without_changing_shift_tab() {
    let project = Project::new();
    let (mut editor, views) = tab_windows(&project, 3);
    for index in [0, 1, 2, 0, 1, 2] {
        editor.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), 10);
        assert_tab_window(&editor, &views[index]);
    }
    for (code, modifiers) in [
        (KeyCode::BackTab, KeyModifiers::SHIFT),
        (KeyCode::Tab, KeyModifiers::SHIFT),
        (KeyCode::BackTab, KeyModifiers::NONE),
    ] {
        editor.key(KeyEvent::new(code, modifiers), 10);
        assert_tab_window(&editor, &views[2]);
    }
    assert_eq!(editor.slots.len(), 3);
}

#[test]
fn closed_tree_tabs_cycle_windows_without_traversing_forward_history() {
    let project = Project::new();
    let target = project.file("jump-target.txt", "zero\none\ntarget position");
    let (mut editor, views) = tab_windows(&project, 2);
    editor.toggle_tree();
    editor.toggle_tree();
    assert!(editor.tree.as_ref().is_some_and(|tree| !tree.visible));
    arm_tab_forward_history(&mut editor, &target);
    let history = editor.jumps.entries().to_vec();
    editor.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), 10);
    assert_tab_window(&editor, &views[0]);
    assert!(editor.jumps.can_forward());
    editor.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), 10);
    assert_tab_window(&editor, &views[1]);
    assert_eq!(editor.jumps.entries(), history.as_slice());
    assert!(editor.jumps.can_forward());
    assert!(editor.tree.as_ref().is_some_and(|tree| !tree.visible));
}

#[test]
fn explicit_control_i_and_alt_right_keep_forward_jump_with_hidden_tree_and_splits() {
    for key in [
        KeyEvent::new(KeyCode::Char('i'), KeyModifiers::CONTROL),
        KeyEvent::new(KeyCode::Right, KeyModifiers::ALT),
    ] {
        let project = Project::new();
        let target = project.file("explicit-jump.txt", "zero\none\ntarget position");
        let (mut editor, views) = tab_windows(&project, 2);
        arm_tab_forward_history(&mut editor, &target);
        editor.key(key, 10);
        assert_eq!(editor.active_window_id(), views[1].id);
        assert_eq!(
            path_identity(editor.doc.path.as_ref().unwrap()),
            path_identity(&target)
        );
        assert_eq!((editor.doc.row, editor.doc.col), (2, 3));
        assert!(!editor.jumps.can_forward());
    }
}

#[test]
fn visible_tree_tabs_return_to_the_last_window_without_traversing_forward_history() {
    let project = Project::new();
    let target = project.file("visible-tree-jump.txt", "zero\none\ntarget position");
    let (mut editor, views) = tab_windows(&project, 2);
    editor.toggle_tree();
    editor.tree.as_mut().unwrap().leave();
    arm_tab_forward_history(&mut editor, &target);
    let history = editor.jumps.entries().to_vec();
    for view in &views {
        assert!(editor.window_focus(view.id));
        editor.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), 10);
        assert_tab_window(&editor, view);
        assert!(editor
            .tree
            .as_ref()
            .is_some_and(|tree| tree.visible && tree.focused));
        assert_eq!(editor.jumps.entries(), history.as_slice());
        assert!(editor.jumps.can_forward());
        editor.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), 10);
        assert_tab_window(&editor, view);
        assert!(editor.tree.as_ref().is_some_and(|tree| !tree.focused));
        assert_eq!(editor.jumps.entries(), history.as_slice());
        assert!(editor.jumps.can_forward());
    }
    assert_eq!(editor.slots.len(), 2, "Tab must not open the jump target");
}

#[test]
fn one_window_tab_without_a_visible_tree_never_traverses_forward_history() {
    for closed_tree in [false, true] {
        let project = Project::new();
        let target = project.file("one-window-jump.txt", "zero\none\ntarget position");
        let (mut editor, views) = tab_windows(&project, 1);
        if closed_tree {
            editor.toggle_tree();
            editor.toggle_tree();
        }
        arm_tab_forward_history(&mut editor, &target);
        let history = editor.jumps.entries().to_vec();
        for key in [
            KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
            KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
            KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT),
        ] {
            editor.key(key, 10);
            assert_tab_window(&editor, &views[0]);
            assert_eq!(editor.jumps.entries(), history.as_slice());
            assert!(editor.jumps.can_forward());
        }
        assert_eq!(editor.slots.len(), 1, "Tab must not open the jump target");
    }
}

#[test]
fn split_tab_shortcut_leaves_insert_visual_prompt_picker_and_terminal_input_alone() {
    let project = Project::new();
    let (mut editor, views) = tab_windows(&project, 2);
    let window = views[1].id;
    editor.begin_insert();
    editor.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), 10);
    assert_eq!(editor.active_window_id(), window);
    assert_eq!(editor.mode, Mode::Insert);
    assert_eq!(editor.doc.line()[2], '\t');
    editor.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), 10);
    editor.enter_visual(Mode::Visual, 1);
    let selection = editor.selection;
    for key in [
        KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
        KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT),
    ] {
        editor.key(key, 10);
        assert_eq!(editor.active_window_id(), window);
        assert_eq!(editor.mode, Mode::Visual);
        assert_eq!(editor.selection, selection);
    }
    editor.leave_visual();
    editor.prompt = Some(Prompt::Command("buffers".into()));
    editor.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), 10);
    assert_eq!(editor.active_window_id(), window);
    assert!(matches!(&editor.prompt, Some(Prompt::Command(value)) if value == "buffers"));
    editor.prompt = None;
    editor.open_buffer_picker();
    editor.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), 10);
    assert_eq!(editor.active_window_id(), window);
    assert!(editor.buffer_picker.is_some());
    assert_eq!(editor.buffer_picker.as_ref().unwrap().selected, 1);
    editor.key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT), 10);
    assert_eq!(editor.buffer_picker.as_ref().unwrap().selected, 0);
    editor.buffer_picker = None;
    // Mark a terminal as focused without spawning a child: the routing guard
    // must consume its keys even before a PTY session has been attached.
    editor.command("lua vimacs.state.toggleterm.active = 'shell'");
    editor.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), 10);
    editor.key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT), 10);
    assert_eq!(editor.active_window_id(), window);
    assert_eq!(
        editor.toggleterm.active().unwrap().as_deref(),
        Some("shell")
    );
}

#[test]
fn mixed_splits_keep_distinct_views_and_resize_the_nearest_boundary() {
    let mut e = editor("first\nsecond\nthird");
    let first = e.active_window_id();
    for key in " ws".chars() {
        e.key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE), 28);
    }
    assert_eq!(e.windows.len(), 2);
    let second = e.active_window_id();
    e.doc.row = 2;
    e.command("vs");
    let third = e.active_window_id();
    let panes = e.current_layout();
    assert_eq!(panes[0].width, 160);
    assert_eq!(panes[0].height, panes[1].y);
    assert_eq!(panes[1].y, panes[2].y);
    assert_eq!(panes[1].width + panes[2].width + 1, 160);
    e.command("wincmd +");
    let grown = e.current_layout();
    assert_eq!(grown[2].height, panes[2].height + 2);
    assert_eq!(grown[2].y + grown[2].height, 29);
    e.command("wincmd h");
    assert_eq!(e.active_window_id(), second);
    e.command("wincmd k");
    assert_eq!(e.active_window_id(), first);
    assert_eq!(e.doc.row, 0);
    e.command("wincmd j");
    assert_eq!(e.doc.row, 2);
    assert!(e.window_focus(third));
    e.command("close");
    assert_eq!(e.current_layout()[1].width, 160);
    e.command("only");
    assert_eq!(e.current_layout().len(), 1);
    assert_eq!(e.current_layout()[0].height, 29);
}

#[test]
fn horizontal_split_obeys_minimum_size_and_lua_opens_a_file() {
    let mut e = editor("one");
    e.screen.size = Some((100, 6));
    e.command("split");
    assert_eq!(e.windows.len(), 1);
    assert!(e.message.contains("height"));
    e.screen.size = Some((100, 24));
    let project = Project::new();
    let other = project.file("bottom.txt", "two");
    e.command(&format!(
        "lua vimacs.window.hsplit([[{}]])",
        other.display()
    ));
    assert_eq!(e.doc.lsp_text(), "two");
    assert_eq!(e.layout_at(100, 0, 6).len(), 1);
    assert_eq!(e.layout_at(100, 0, 24).len(), 2);
    e.command("wincmd k");
    assert_eq!(e.doc.lsp_text(), "one");
    e.command("close");
    assert_eq!(e.doc.lsp_text(), "two");
}

#[test]
fn nested_splits_render_both_status_lines_and_restore_overlays() {
    use std::num::NonZeroU16;
    let mut e = editor("top\nsecond\nbottom");
    e.command("sp");
    e.doc.row = 2;
    e.scroll_row = 2;
    e.command("vs");
    let mut parser = vt100::Parser::new(
        NonZeroU16::new(25).unwrap(),
        NonZeroU16::new(100).unwrap(),
        0,
    );
    let frame = |e: &mut Editor, parser: &mut vt100::Parser| {
        let mut bytes = Vec::new();
        e.draw_at(&mut bytes, 100, 25).unwrap();
        parser.process(&bytes);
    };
    frame(&mut e, &mut parser);
    let contents = parser.screen().contents();
    assert!(contents.lines().next().unwrap().contains("top"));
    assert!(contents.lines().nth(11).unwrap().contains("W1"));
    assert_eq!(
        contents.lines().nth(12).unwrap().matches("bottom").count(),
        2
    );
    assert_eq!(parser.screen().cursor_position().0, 12);
    e.open_buffer_picker();
    frame(&mut e, &mut parser);
    e.buffer_picker = None;
    frame(&mut e, &mut parser);
    // The global minibuffer reports the most recent command. Compare the pane rows.
    assert!(parser
        .screen()
        .contents()
        .lines()
        .take(24)
        .eq(contents.lines().take(24)));
}

fn modified(editor: &mut Editor, key: char, modifiers: KeyModifiers) {
    editor.key(KeyEvent::new(KeyCode::Char(key), modifiers), 10);
}

#[test]
fn held_alt_can_build_navigate_and_balance_nested_splits() {
    let mut e = editor("shared");
    let alt = KeyModifiers::ALT;
    modified(&mut e, 'd', alt);
    modified(&mut e, 's', alt);
    assert_eq!(e.windows.len(), 3);
    assert_eq!(e.active_window_id(), 3);
    let initial = e.current_layout();
    modified(&mut e, 'k', alt);
    assert_eq!(e.active_window_id(), 2);
    modified(&mut e, 'j', alt);
    assert_eq!(e.active_window_id(), 3);
    modified(&mut e, 'h', alt);
    assert_eq!(e.active_window_id(), 1);
    modified(&mut e, 'l', alt);
    assert_ne!(e.active_window_id(), 1);
    modified(&mut e, '2', alt);
    assert_eq!(e.active_window_id(), 2);
    modified(&mut e, 'w', alt);
    assert_eq!(e.active_window_id(), 3);
    modified(&mut e, 'W', alt | KeyModifiers::SHIFT);
    assert_eq!(e.active_window_id(), 2);

    let mut grow = KeyEvent::new(KeyCode::Right, alt | KeyModifiers::SHIFT);
    grow.kind = KeyEventKind::Repeat;
    e.key(grow, 10);
    e.key(grow, 10);
    assert_eq!(e.current_layout()[1].width, initial[1].width + 10);
    modified(&mut e, 'J', alt | KeyModifiers::SHIFT);
    assert_eq!(e.current_layout()[1].height, initial[1].height + 2);
    modified(&mut e, 'e', alt);
    assert_eq!(e.current_layout(), initial);
    assert_eq!(e.doc.lsp_text(), "shared");
    assert!(!e.doc.dirty);
}

#[test]
fn window_modifier_can_be_moved_or_disabled_without_disturbing_input() {
    let mut e = editor("");
    let alt = KeyModifiers::ALT;
    let both = alt | KeyModifiers::CONTROL;
    e.command("winmod ctrl-alt");
    modified(&mut e, 'd', alt);
    assert_eq!(e.windows.len(), 1);
    modified(&mut e, 'd', both);
    assert_eq!(e.windows.len(), 2);
    modified(&mut e, ' ', KeyModifiers::NONE);
    assert!(e.lua.key_pending());
    modified(&mut e, 'h', both);
    assert!(!e.lua.key_pending());
    assert_eq!(e.active_window_id(), 1);
    e.command("winmod off");
    modified(&mut e, 'l', both);
    modified(&mut e, 'l', alt);
    assert_eq!(e.active_window_id(), 1);
    e.command("winmod option");
    modified(&mut e, 'l', alt);
    assert_eq!(e.active_window_id(), 2);

    modified(&mut e, 'i', KeyModifiers::NONE);
    modified(&mut e, 'h', alt);
    modified(&mut e, 's', alt);
    modified(&mut e, '@', KeyModifiers::NONE);
    assert_eq!(e.doc.lsp_text(), "@");
    e.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), 10);
    modified(&mut e, ':', KeyModifiers::NONE);
    modified(&mut e, 'd', alt);
    assert!(matches!(e.prompt, Some(Prompt::Command(ref command)) if command.is_empty()));
    assert_eq!(e.active_window_id(), 2);
    assert_eq!(e.windows.len(), 2);
}

#[test]
fn tree_splits_keep_unsaved_buffer_and_focus_selected_file() {
    for (key, search) in [('v', false), ('s', false), ('v', true), ('s', true)] {
        let project = Project::new();
        let target = project.file("vs.rs", "second");
        let mut e = editor("first");
        e.doc.insert('!');
        let mut tree = TreePlugin::new(e.lua.clone(), &project.0).unwrap();
        tree.toggle().unwrap();
        e.tree = Some(tree);
        if search {
            for c in "/vs".chars() {
                e.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE), 30);
            }
            assert_eq!(e.windows.len(), 1);
        }
        e.key(
            KeyEvent::new(
                KeyCode::Char(key),
                if search {
                    KeyModifiers::CONTROL
                } else {
                    KeyModifiers::NONE
                },
            ),
            30,
        );
        assert_eq!(e.windows.len(), 2, "{key} search={search} {}", e.message);
        let layout = e.current_layout();
        assert_eq!(layout[1].x > layout[0].x, key == 'v');
        assert_eq!(layout[1].y > layout[0].y, key == 's');
        assert_eq!(e.active_window, 1);
        assert_eq!(e.doc.path.as_ref(), Some(&target));
        assert!(!e.tree.as_ref().unwrap().focused);
        e.window_focus(e.windows[0].id);
        assert!(e.doc.dirty);
        assert_eq!(e.doc.line().iter().collect::<String>(), "!first");
    }
}

#[test]
fn tree_split_failure_keeps_layout_and_focus() {
    let project = Project::new();
    let target = project.file("broken", "");
    std::fs::write(&target, [0xff]).unwrap();
    let mut e = editor("first");
    let mut tree = TreePlugin::new(e.lua.clone(), &project.0).unwrap();
    tree.toggle().unwrap();
    e.tree = Some(tree);
    for expected in ["Open error", "Not enough width"] {
        e.key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE), 30);
        assert!(e.message.contains(expected), "{}", e.message);
        assert_eq!(e.windows.len(), 1);
        assert_eq!(e.slots.len(), 1);
        assert!(e.tree.as_ref().unwrap().focused);
        std::fs::write(&target, "valid").unwrap();
        e.screen.size = Some((35, 30));
    }
}

#[test]
fn tree_and_leader_picker_respect_configured_split_positions() {
    for (key, picker) in [('a', false), ('b', false), ('v', true), ('s', true)] {
        let project = Project::new();
        let target = project.file("unique.lua", "return true");
        let mut e = editor("first");
        e.doc.insert('!');
        e.lua
            .eval(
                r#"require("vimacs.tree").setup {
            vertical="left",horizontal="above",vertical_key="a",horizontal_key="b"
        }"#,
            )
            .unwrap();
        let mut tree = TreePlugin::new(e.lua.clone(), &project.0).unwrap();
        if !picker {
            tree.toggle().unwrap();
        }
        e.tree = Some(tree);
        if picker {
            for c in " ffuniq".chars() {
                e.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE), 30);
            }
            assert!(!e.tree.as_ref().unwrap().visible);
            assert_eq!(
                e.tree
                    .as_ref()
                    .unwrap()
                    .view(10)
                    .unwrap()
                    .finder
                    .unwrap()
                    .query,
                "uniq"
            );
        }
        let old = e.windows[0].id;
        e.key(
            KeyEvent::new(
                KeyCode::Char(key),
                if picker {
                    KeyModifiers::CONTROL
                } else {
                    KeyModifiers::NONE
                },
            ),
            30,
        );
        assert_eq!(e.windows.len(), 2, "{key} {}", e.message);
        assert_eq!(e.active_window, 0);
        assert_eq!(e.windows[1].id, old);
        assert_eq!(e.doc.path.as_ref(), Some(&target));
        let layout = e.current_layout();
        assert_eq!(layout[1].x > layout[0].x, matches!(key, 'a' | 'v'));
        e.window_focus(old);
        assert!(e.doc.dirty);
        assert_eq!(e.doc.line().iter().collect::<String>(), "!first");
    }
}

#[test]
fn tree_draws_guides_and_supports_optional_nerd_font() {
    let project = Project::new();
    std::fs::create_dir(project.0.join("src")).unwrap();
    project.file("src/main.rs", "");
    project.file("src/test.lua", "");
    let e = editor("");
    let tree = TreePlugin::new(e.lua.clone(), &project.0).unwrap();
    tree.on_key("l").unwrap();
    let v = tree.view(8).unwrap();
    assert!(v.lines[1].starts_with("├ "));
    assert!(v.lines[2].starts_with("└ "));
    assert_ne!(v.styles[1].color, v.styles[2].color);
    e.lua
        .eval("require('vimacs.tree').setup{icons='nerd'}")
        .unwrap();
    assert!(tree.view(8).unwrap().lines[2].contains(''));
    e.lua
        .eval("require('vimacs.tree').setup{icons='none',guides=false}")
        .unwrap();
    assert_eq!(tree.view(8).unwrap().lines[2], "  test.lua");
}

#[test]
fn zoom_preserves_nested_layout_and_cycles_views() {
    let mut e = editor("first\nsecond");
    e.command("zoom");
    assert!(!e.window_zoomed);
    assert!(e.window_split());
    e.window_resize(8);
    assert!(e.split_axis(windows::Axis::Rows));
    let before = e.current_layout();
    let ids: Vec<_> = e.windows.iter().map(|w| w.id).collect();
    e.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL), 30);
    e.key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE), 30);
    assert!(e.window_zoomed);
    assert_eq!(e.current_layout().len(), 1);
    let mut frame = Vec::new();
    e.draw_at(&mut frame, 160, 30).unwrap();
    assert!(String::from_utf8(frame)
        .unwrap()
        .contains("Ctrl+W z Restore"));
    e.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), 30);
    assert_eq!(e.current_layout()[0].window, 0);
    for c in " wz".chars() {
        e.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE), 30);
    }
    assert_eq!(e.current_layout(), before);
    assert_eq!(e.windows.iter().map(|w| w.id).collect::<Vec<_>>(), ids);
    e.lua_command("lua vimacs.window.zoom()");
    assert!(e.window_zoomed);
    assert!(e.window_close());
    assert!(!e.window_zoomed);
    assert_eq!(e.current_layout().len(), 2);
}

#[test]
fn preview_scroll_search_and_open_exact_row_in_each_layout() {
    use KeyCode::*;
    for split in [None, Some('v'), Some('s')] {
        let project = Project::new();
        let data = (1..=90)
            .map(|i| {
                if i == 45 || i == 72 {
                    format!("München {i}")
                } else {
                    format!("entry {i}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let target = project.file("notes.txt", &data);
        let mut e = editor("original");
        let mut tree = TreePlugin::new(e.lua.clone(), &project.0).unwrap();
        tree.toggle().unwrap();
        e.tree = Some(tree);
        let key = |e: &mut Editor, c| e.key(KeyEvent::new(c, KeyModifiers::NONE), 28);
        let draw = |e: &mut Editor| {
            let mut out = Vec::new();
            e.draw_at(&mut out, 160, 30).unwrap();
            let mut vt = vt100::Parser::new(
                std::num::NonZeroU16::new(30).unwrap(),
                std::num::NonZeroU16::new(160).unwrap(),
                0,
            );
            vt.process(&out);
            vt.screen().contents()
        };
        key(&mut e, Char('/'));
        assert!(draw(&mut e).contains("File Preview"));
        key(&mut e, Right);
        key(&mut e, PageDown);
        draw(&mut e);
        assert!(e.screen.finder.preview.as_ref().unwrap().row > 5);
        key(&mut e, Char('/'));
        e.pasted("mÜnchen");
        let frame = draw(&mut e);
        assert!(
            frame.contains("1/2") && frame.contains("45  München 45"),
            "{frame}"
        );
        key(&mut e, Down);
        assert!(draw(&mut e).contains("72  München 72"));
        assert_eq!(e.slots.len(), 1);
        assert_eq!(e.doc.lsp_text(), "original");
        if let Some(c) = split {
            e.key(KeyEvent::new(Char(c), KeyModifiers::CONTROL), 28);
        } else {
            key(&mut e, Enter);
        }
        assert_eq!(e.windows.len(), if split.is_some() { 2 } else { 1 });
        assert_eq!(e.doc.path.as_ref(), Some(&target));
        assert_eq!(e.doc.row, 71);
        assert!(!e.tree.as_ref().unwrap().focused);
    }
}

#[test]
fn finder_preview_reads_unsaved_lines_and_keeps_filename_query() {
    use KeyCode::*;
    let project = Project::new();
    let path = project.file("notes.txt", "before\nafter");
    let mut e = editor("before\nafter");
    e.doc.path = Some(path.clone());
    e.doc.insert_text("added\nunsaved\n");
    let mut tree = TreePlugin::new(e.lua.clone(), &project.0).unwrap();
    tree.toggle().unwrap();
    e.tree = Some(tree);
    let key = |e: &mut Editor, c| e.key(KeyEvent::new(c, KeyModifiers::NONE), 28);
    for c in "/not".chars() {
        key(&mut e, Char(c));
    }
    e.draw_at(&mut Vec::new(), 160, 30).unwrap();
    e.key(KeyEvent::new(Char('f'), KeyModifiers::CONTROL), 28);
    e.pasted("unsaved");
    assert_eq!(e.screen.finder.preview.as_ref().unwrap().row, 1);
    key(&mut e, Left);
    assert_eq!(
        e.tree
            .as_ref()
            .unwrap()
            .view(10)
            .unwrap()
            .finder
            .unwrap()
            .query,
        "not"
    );
    key(&mut e, Enter);
    assert_eq!(e.doc.row, 1);
    assert!(e.doc.dirty);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "before\nafter");
}

#[test]
fn compact_and_disabled_finders_release_preview_focus() {
    use KeyCode::*;
    let project = Project::new();
    project.file("demo.txt", "one\ntwo\nthree");
    for (width, enabled) in [(60, true), (160, false)] {
        let mut e = editor("original");
        let mut tree = TreePlugin::new(e.lua.clone(), &project.0).unwrap();
        tree.toggle().unwrap();
        e.tree = Some(tree);
        let key = |e: &mut Editor, c| e.key(KeyEvent::new(c, KeyModifiers::NONE), 28);
        key(&mut e, Char('/'));
        e.draw_at(&mut Vec::new(), 160, 30).unwrap();
        key(&mut e, Right);
        key(&mut e, End);
        e.popups.preview = enabled;
        e.draw_at(&mut Vec::new(), width, 30).unwrap();
        assert!(e.screen.finder.preview.is_none());
        key(&mut e, Char('d'));
        assert_eq!(
            e.tree
                .as_ref()
                .unwrap()
                .view(10)
                .unwrap()
                .finder
                .unwrap()
                .query,
            "d"
        );
        key(&mut e, Enter);
        assert_eq!(e.doc.row, 0);
    }
}

#[test]
fn swap_splits_follows_dirty_file_without_changing_geometry() {
    let project = Project::new();
    let mut e = editor("left");
    let right = project.file("right.txt", "hello\nworld");
    e.open_in_window(right.clone(), Some((windows::Axis::Columns, false)));
    e.command("wincmd >");
    let layout = e.current_layout();
    let id = e.active_window_id();
    e.doc.row = 1;
    e.doc.insert('!');
    e.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL), 28);
    e.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE), 28);
    assert_eq!(e.active_window, 0);
    assert_eq!(e.current_layout(), layout);
    assert_eq!(e.active_window_id(), id);
    assert_eq!(e.doc.path.as_ref(), Some(&right));
    assert!(e.doc.dirty);
    assert_eq!((e.doc.row, e.doc.col), (1, 1));
    e.window_cycle(true);
    assert_eq!(e.doc.lsp_text(), "left");
    e.command("swap");
    assert_eq!(e.active_window, 0);
    e.window_cycle(true);
    assert_eq!(e.doc.lsp_text(), "hello\n!world");
}

#[test]
fn swap_horizontal_shared_views_and_single_window() {
    let mut e = editor("one\ntwo\nthree");
    e.command("swap");
    assert_eq!(e.windows.len(), 1);
    e.command("wincmd s");
    e.doc.row = 2;
    e.command("zoom");
    e.command("lua vimacs.window.swap()");
    assert!(!e.window_zoomed);
    assert_eq!(e.active_window, 0);
    assert_eq!(e.doc.row, 2);
    e.window_cycle(true);
    assert_eq!(e.doc.row, 0);
    e.command("wincmd x");
    assert_eq!(e.active_window, 0);
}

#[test]
fn zoom_rail_tracks_focus_and_restores_text_origin() {
    use std::num::NonZeroU16;
    let mut e = editor("example");
    e.command("vs");
    e.command("sp");
    e.command("zoom");
    let mut terminal = vt100::Parser::new(
        NonZeroU16::new(25).unwrap(),
        NonZeroU16::new(100).unwrap(),
        0,
    );
    let mut draw = |e: &mut Editor| {
        let mut bytes = Vec::new();
        e.draw_at(&mut bytes, 100, 25).unwrap();
        terminal.process(&bytes);
        terminal.screen().contents()
    };
    let zoomed = draw(&mut e);
    assert!(zoomed.contains("ZOOM 3/3"));
    assert!(zoomed.lines().next().unwrap().starts_with("▏ 1  example"));
    assert!(zoomed.contains('▎'));
    e.window_cycle(true);
    let first = draw(&mut e);
    assert!(first.contains("ZOOM 1/3") && first.contains('▏'));
    assert!(first.lines().next().unwrap().starts_with("▎ 1  example"));
    e.command("zoom");
    let normal = draw(&mut e);
    assert!(normal.contains("example"));
    assert!(!normal.contains("ZOOM") && !normal.contains('▎') && !normal.contains('▏'));
    e.command("zoom");
    let mut narrow = Vec::new();
    e.draw_at(&mut narrow, 22, 10).unwrap();
    let narrow = String::from_utf8(narrow).unwrap();
    assert!(narrow.contains("ZOOM 1/3") && !narrow.contains('▎'));
}

#[test]
fn tree_auto_close_is_optional_and_only_follows_successful_opens() {
    for (enabled, keys) in [
        (false, "\n"),
        (true, "\n"),
        (true, "v"),
        (true, "s"),
        (true, "/demo\n"),
    ] {
        let project = Project::new();
        let file = project.file("demo.txt", "hello");
        let mut e = editor("original");
        if enabled {
            e.command("lua require('vimacs.tree').setup{close_on_open=true}");
        }
        let mut tree = TreePlugin::new(e.lua.clone(), &project.0).unwrap();
        tree.toggle().unwrap();
        e.tree = Some(tree);
        for c in keys.chars() {
            let code = if c == '\n' {
                KeyCode::Enter
            } else {
                KeyCode::Char(c)
            };
            e.key(KeyEvent::new(code, KeyModifiers::NONE), 28);
        }
        assert_eq!(e.doc.path.as_ref(), Some(&file));
        let tree = e.tree.as_ref().unwrap();
        assert_eq!(tree.visible, !enabled);
        assert!(!tree.focused);
    }
    let project = Project::new();
    let folder = project.0.join("src");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("invalid.txt"), [0xff]).unwrap();
    let mut e = editor("untouched");
    e.command("lua require('vimacs.tree').setup{close_on_open=true}");
    let mut tree = TreePlugin::new(e.lua.clone(), &project.0).unwrap();
    tree.toggle().unwrap();
    e.tree = Some(tree);
    for code in [KeyCode::Enter, KeyCode::Down, KeyCode::Enter] {
        e.key(KeyEvent::new(code, KeyModifiers::NONE), 28);
        assert!(e.tree.as_ref().is_some_and(|t| t.visible && t.focused));
    }
    assert!(e.message.contains("Open error"), "{}", e.message);
}
