use super::*;
use std::fs;

fn setup(text: &str) -> (tempfile::TempDir, Editor) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("work.org");
    fs::write(&path, text).unwrap();
    let mut e = Editor::new(Document::open(path).unwrap());
    e.sync_lua_events();
    e.command(&format!(
        "lua require('vimacs.org').setup{{directory=[=[{}]=]}}",
        tmp.path().display()
    ));
    assert!(!e.message.contains("error"), "{}", e.message);
    (tmp, e)
}

fn press(e: &mut Editor, key: KeyCode, m: KeyModifiers) {
    e.key(KeyEvent::new(key, m), 28);
    e.sync_lua_events();
}
fn frame(e: &mut Editor) -> String {
    let mut out = Vec::new();
    e.draw_at(&mut out, 160, 30).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn outline_keys_and_undo() {
    use KeyCode::*;
    let text = "* One\n- [ ] a\n** Child\nbody\n* Two\n";
    let (_tmp, mut e) = setup(text);
    assert!(frame(&mut e).contains("[0/1]"), "{}", e.message);
    press(&mut e, Tab, KeyModifiers::NONE);
    assert!(e.signs.hidden(1, 2), "{}", e.message);
    press(&mut e, Char('j'), KeyModifiers::NONE);
    assert_eq!(e.doc.row, 4);
    press(&mut e, BackTab, KeyModifiers::SHIFT);
    assert!(!e.signs.hidden(1, 2));
    press(&mut e, Up, KeyModifiers::ALT);
    assert_eq!(
        e.doc.lsp_text(),
        "* Two\n* One\n- [ ] a\n** Child\nbody\n",
        "{}",
        e.message
    );
    e.command("undo");
    assert_eq!(e.doc.lsp_text(), text);
    e.doc.row = 1;
    press(&mut e, Enter, KeyModifiers::NONE);
    assert!(frame(&mut e).contains("[1/1]"));
    e.doc.row = 0;
    for c in " ot".chars() {
        press(&mut e, Char(c), KeyModifiers::NONE)
    }
    assert!(e.doc.lsp_text().starts_with("* TODO One"), "{}", e.message);
    e.command("org schedule 2027-01-03");
    e.command("org deadline 2027-02-29");
    assert!(!e.doc.lsp_text().contains("DEADLINE"));
    e.command("org deadline 2027-02-28");
    assert!(
        e.doc
            .lsp_text()
            .contains("SCHEDULED: <2027-01-03 Sun> DEADLINE: <2027-02-28 Sun>"),
        "{}",
        e.message
    );
}

#[test]
fn capture_search_and_split() {
    use KeyCode::*;
    let (tmp, mut e) = setup("* TODO First\n");
    e.command("capture");
    assert!(e.extensions.visible(), "{}", e.message);
    e.pasted("Küche");
    press(&mut e, Enter, KeyModifiers::NONE);
    let path = tmp.path().join("inbox.org");
    assert!(path.exists(), "{}", e.message);
    assert_eq!(fs::read_to_string(&path).unwrap(), "* TODO Küche\n");
    assert_eq!(e.doc.lsp_text(), "* TODO First\n");
    e.command("agenda");
    assert!(frame(&mut e).contains("Küche"), "{}", e.message);
    e.pasted("Küch");
    press(&mut e, Char('v'), KeyModifiers::CONTROL);
    assert_eq!(e.windows.len(), 2, "{}", e.message);
    assert_eq!(e.doc.lsp_text(), "* TODO Küche\n");
}

#[test]
fn dirty_tasks_and_stale_agenda() {
    use KeyCode::*;
    let (tmp, mut e) = setup("* TODO One\n");
    e.command("org todo");
    e.command("agenda");
    assert!(frame(&mut e).contains("IN_PROGRESS"), "{}", e.message);
    press(&mut e, Char('t'), KeyModifiers::CONTROL);
    assert_eq!(e.doc.lsp_text(), "* WAITING One\n", "{}", e.message);
    assert_eq!(
        fs::read_to_string(tmp.path().join("work.org")).unwrap(),
        "* TODO One\n"
    );
    let file = tmp.path().join("other.org");
    fs::write(&file, "* TODO Second\n").unwrap();
    e.command("agenda");
    e.pasted("Second");
    fs::write(&file, "* TODO External\n").unwrap();
    press(&mut e, Char('t'), KeyModifiers::CONTROL);
    assert_eq!(fs::read_to_string(file).unwrap(), "* TODO External\n");
}

#[test]
fn filters_reload_and_custom_keys() {
    use KeyCode::*;
    let (tmp,mut e)=setup("* TODO Past\nDEADLINE: <2000-01-01 Sat>\n* DONE Finished\n* TODO Future\nSCHEDULED: <2099-01-01 Thu>\n* TODO Undated\n#+begin_src text\n* TODO Ignored\n#+end_src\n");
    e.command("agenda today");
    let mut out = Vec::new();
    e.extensions.paint(&mut out, 160, 30).unwrap();
    let today = String::from_utf8(out).unwrap();
    assert!(
        today.contains("Past") && !today.contains("Future") && !today.contains("Undated"),
        "{today}"
    );
    press(&mut e, Char('a'), KeyModifiers::CONTROL);
    let mut out = Vec::new();
    e.extensions.paint(&mut out, 160, 30).unwrap();
    let all = String::from_utf8(out).unwrap();
    assert!(
        all.contains("Future")
            && all.contains("Undated")
            && !all.contains("Finished")
            && !all.contains("Ignored")
    );
    press(&mut e, Esc, KeyModifiers::NONE);
    e.command(&format!(
        "lua require('vimacs.org').setup{{directory=[=[{}]=],keys={{fold='f6'}}}}",
        tmp.path().display()
    ));
    e.command("reload org");
    press(&mut e, Tab, KeyModifiers::NONE);
    assert!(!e.signs.hidden(1, 1));
    press(&mut e, F(6), KeyModifiers::NONE);
    assert!(e.signs.hidden(1, 1), "{}", e.message);
}

#[test]
fn lazy_org_and_nested_progress() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("notes.org");
    let text = "* Main [0%]\n** Test [/]\n- [ ] 1\n- [ ] 2\n";
    fs::write(&path, text).unwrap();
    let mut e = Editor::new(Document::empty());
    e.sync_lua_events();
    e.with_lua(10, |rt| rt.eval("assert(not package.loaded['vimacs.org'])"))
        .unwrap();
    e.open_in_window(path, None);
    e.sync_lua_events();
    e.doc.row = 2;
    press(&mut e, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(
        e.doc.lsp_text(),
        "* Main [50%]\n** Test [1/2]\n- [X] 1\n- [ ] 2\n",
        "{}",
        e.message
    );
    e.command("undo");
    assert_eq!(e.doc.lsp_text(), text);
}
