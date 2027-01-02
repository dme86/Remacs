use super::*;

fn keys(e: &mut Editor, sequence: &str) {
    for c in sequence.chars() {
        e.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE), 20);
    }
}
fn source() -> Editor {
    let mut doc = Document::from_text(
        "fn outer() {\n    fn inner() {\n        run();\n    }\n}\nfn second() {\n    go();\n}\n",
    );
    doc.path = Some("fold.rs".into());
    let mut e = Editor::new(doc);
    e.sync_lua_events();
    e
}
#[test]
fn nested_functions_and_jumps() {
    let mut e = source();
    e.doc.row = 2;
    keys(&mut e, "za");
    assert_eq!(e.doc.row, 1, "{}", e.message);
    assert!(e.signs.hidden(1, 2));
    keys(&mut e, "kzc");
    assert!(e.signs.hidden(1, 1));
    keys(&mut e, "zo");
    assert!(!e.signs.hidden(1, 1));
    assert!(e.signs.hidden(1, 2));
    keys(&mut e, "zMj");
    assert_eq!(e.doc.row, 5);
    assert!(e.signs.hidden(1, 6));
    keys(&mut e, "3G");
    assert_eq!(e.doc.row, 2);
    assert!(!e.signs.hidden(1, 2));
    assert!(e.signs.hidden(1, 6));
    keys(&mut e, "zR");
    assert!(!e.signs.hidden(1, 6));
    assert!(!e.doc.dirty);
}

#[test]
fn fold_marker_coexists_with_gutter_and_resets_after_edit() {
    let mut e = source();
    e.command("lua vimacs.ui.gutter(nil,{{row=1,glyph='+',color='#00FF00'}}); vimacs.state.fold_marker={glyph='▶',color='#FFFF00'}");
    keys(&mut e, "zc");
    let mut frame = Vec::new();
    e.draw_at(&mut frame, 110, 24).unwrap();
    let text = String::from_utf8(frame).unwrap();
    assert!(
        text.contains('▶') && text.contains('+') && text.contains("4 lines"),
        "{}",
        e.message
    );
    assert!(!text.contains("run();"));
    keys(&mut e, "x");
    assert!(!e.signs.hidden(1, 2));
}

#[test]
fn different_word_classes_counts_and_ends() {
    let mut e = Editor::new(Document::from_text("ä_1::bar baz\n\nqux"));
    for (sequence, col) in [
        ("w", 3),
        ("w", 5),
        ("B", 0),
        ("W", 9),
        ("2b", 3),
        ("e", 4),
        ("E", 7),
        ("ge", 4),
        ("gE", 0),
        ("2e", 4),
    ] {
        keys(&mut e, sequence);
        assert_eq!(e.doc.col, col, "{sequence}: {}", e.message);
    }
    keys(&mut e, "2W");
    assert_eq!((e.doc.row, e.doc.col), (1, 0));
    keys(&mut e, "e");
    assert_eq!((e.doc.row, e.doc.col), (2, 2));
    keys(&mut e, "gE");
    assert_eq!((e.doc.row, e.doc.col), (1, 0));
}
#[test]
fn sentences_paragraphs_and_visual_selection() {
    let mut e = Editor::new(Document::from_text("Hi!  Two. Three?\nNext line\n\nLast."));
    for (sequence, row, col) in [
        (")", 0, 5),
        ("2)", 1, 0),
        ("(", 0, 10),
        ("}", 2, 0),
        (")", 3, 0),
        ("{", 2, 0),
        ("(", 1, 0),
    ] {
        keys(&mut e, sequence);
        assert_eq!((e.doc.row, e.doc.col), (row, col), "{sequence}");
    }
    keys(&mut e, "ggvE");
    assert_eq!(e.doc.text_in_range(e.selection.unwrap()), "Hi!");
}
