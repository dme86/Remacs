//! Opt-in, dependency-free release measurements. See make bench.
use super::*;
use std::hint::black_box;

fn measure(label: &str, count: usize, mut sample: impl FnMut()) {
    sample(); // Warm the VM, syntax cache and allocator.
    let mut times = Vec::new();
    for _ in 0..9 {
        let start = Instant::now();
        for _ in 0..count {
            sample();
        }
        times.push(start.elapsed().as_secs_f64() * 1e6 / count as f64);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "{label:38} median {:10.2} us/op   min {:10.2} us/op",
        times[4], times[0]
    );
}

fn dispatch(editor: &mut Editor, command: &str) {
    assert!(editor.with_lua(24, |lua| lua.execute(command, "")).unwrap());
    editor.drain_lua_actions();
    assert_eq!(editor.extensions.error, None);
}

#[test]
#[ignore = "run make bench for release timings"]
fn editor_costs() {
    if std::env::var_os("VIMACS_BENCH").is_none() {
        return;
    }
    for n in [10_000, 100_000] {
        let mut editor = Editor::new(Document::from_text(
            &vec!["0123456789abcdef".repeat(4); n].join("\n"),
        ));
        editor.extensions.headless = true;
        assert_eq!(editor.doc.lines.len(), n);
        editor.doc.begin_change();
        editor.doc.record_rows(0, 1, 1);
        println!(
            "{n} lines, {} bytes per single-line undo entry (estimated)",
            editor.doc.history.retained_bytes()
        );
        editor.doc.history.undo.clear();
        measure("single-line undo capture + drop", 1000, || {
            editor.doc.begin_change();
            editor.doc.record_rows(0, 1, 1);
            black_box(editor.doc.history.retained_bytes());
            editor.doc.history.undo.clear();
        });
        editor
            .lua
            .eval(
                r#"
          local b = vimacs.buffer
          local function edit(d)
            d.lines[1] = (d.lines[1]:sub(1,1)=="X" and "Y" or "X") .. d.lines[1]:sub(2)
          end
          vimacs.commands.add("full", function() b.transaction(nil, edit) end)
          vimacs.commands.add("single", function() b.edit_range(nil, 1, 1, edit) end)
        "#,
            )
            .unwrap();
        for command in ["full", "single"] {
            measure(&format!("Lua {command} edit + undo capture"), 1, || {
                dispatch(&mut editor, command);
                assert_eq!(editor.doc.history.undo.len(), 1);
                editor.doc.history.undo.clear();
            });
        }
    }

    let mut editor = Editor::new(Document::empty());
    editor.extensions.headless = true;
    editor
        .lua
        .eval(
            r#"
      local v = vimacs
      v.commands.add("cycle",function()
        local id = v.ui.picker({lines={"a","b"}},function() error("unexpected callback") end)
        v.ui.close(id)
      end)
      v.commands.add("timer",function()
        local token = v.async.timer(60000,function() error("unexpected timer") end)
        assert(v.async.cancel(token))
      end)
    "#,
        )
        .unwrap();
    measure("picker create + close", 500, || {
        dispatch(&mut editor, "cycle")
    });
    measure("timer create + cancel (dispatch)", 20, || {
        dispatch(&mut editor, "timer")
    });
    assert!(!editor.extensions.visible() && !editor.extensions.pending());
    editor
        .lua
        .eval(
            r#"
        for _,entry in ipairs(vimacs.plugins.inspect()) do
          assert(not entry.name:match("^job%-"), "callback leaked")
        end
    "#,
        )
        .unwrap();
}
