//! Compare bounded in-memory snapshots against local Git blobs off the UI thread.
use super::*;
use mlua::Table;
use similar::{DiffTag, TextDiff};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

const LIMIT: usize = 1024 * 1024;
const REFRESH: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Add,
    Change,
    Delete,
    TopDelete,
    ChangeDelete,
    Untracked,
}

#[derive(Clone, Copy)]
struct Sign {
    glyph: char,
    color: Color,
}

pub fn validate(t: Table) -> mlua::Result<()> {
    sign(t).map(drop)
}
fn sign(t: Table) -> mlua::Result<Sign> {
    let glyph = t
        .get::<String>("glyph")?
        .parse::<char>()
        .ok()
        .filter(|ch| ch.width() == Some(1))
        .ok_or_else(|| mlua::Error::external("expected one single-cell glyph"))?;
    let [r, g, b] = number_style::parse_rgb(&t.get::<String>("color")?)
        .ok_or_else(|| mlua::Error::external("expected #RRGGBB"))?;
    Ok(Sign {
        glyph,
        color: Color::Rgb { r, g, b },
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Changes {
    rows: Vec<Option<Kind>>,
    hunks: Vec<usize>,
}

fn compare(old: &str, new: &str) -> Changes {
    let mut changes = Changes::default();
    if old == new {
        return changes;
    }
    let old = old.replace("\r\n", "\n");
    let new = new.replace("\r\n", "\n");
    if old == new {
        return changes;
    }
    let old: Vec<_> = old.split_inclusive('\n').collect();
    let new: Vec<_> = new.split_inclusive('\n').collect();
    let diff = TextDiff::configure()
        .timeout(Duration::from_millis(150))
        .diff_slices(&old, &new);
    changes.rows.resize(new.len().max(1), None);
    for op in diff.ops() {
        let (tag, before, after) = op.as_tag_tuple();
        if tag == DiffTag::Equal {
            continue;
        }
        if after.is_empty() {
            let row = after.start.saturating_sub(1);
            changes.hunks.push(row);
            changes.rows[row] = Some(if row == 0 && after.start == 0 {
                Kind::TopDelete
            } else {
                Kind::Delete
            });
        } else {
            changes.hunks.push(after.start);
            for (offset, row) in after.clone().enumerate() {
                changes.rows[row] = Some(if offset >= before.len() {
                    Kind::Add
                } else if before.len() > after.len() && row + 1 == after.end {
                    Kind::ChangeDelete
                } else {
                    Kind::Change
                });
            }
        }
    }
    changes
}

enum Base {
    Blob(String),
    New,
    Skip,
}

fn baseline(path: &Path, head: bool) -> Option<Base> {
    let dir = path.parent()?;
    let name = path.file_name()?.to_str()?;
    if path.is_symlink() || !dir.ancestors().any(|d| d.join(".git").exists()) {
        return None;
    }
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .current_dir(dir)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .args(["--literal-pathspecs", "--no-pager"])
            .args(args)
            .output()
            .ok()?;
        result.status.success().then_some(result.stdout)
    };
    let spec = format!("{}:./{name}", if head { "HEAD" } else { "" });
    if let Some(size) = git(&["cat-file", "-s", &spec]) {
        if std::str::from_utf8(&size)
            .ok()?
            .trim()
            .parse::<usize>()
            .ok()?
            > LIMIT
        {
            return None;
        }
        let data = git(&["cat-file", "blob", &spec])?;
        if data.contains(&0) {
            return None;
        }
        return Some(Base::Blob(String::from_utf8(data).ok()?));
    }
    // A missing blob may also mean an ignored file, missing Git, or no repository.
    if !path.exists() {
        let status = Command::new("git")
            .current_dir(dir)
            .args(["check-ignore", "-q", "--", name])
            .status()
            .ok()?;
        return (status.code() == Some(1)).then_some(Base::New);
    }
    if !git(&[
        "ls-files",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
        name,
    ])?
    .is_empty()
    {
        return Some(Base::New);
    }
    if head && !git(&["ls-files", "--cached", "-z", "--", name])?.is_empty() {
        return Some(Base::Blob(String::new()));
    }
    None
}

#[derive(Clone, PartialEq, Eq)]
struct Snapshot {
    id: u64,
    path: PathBuf,
    revision: u64,
}
struct ResultSet {
    key: Snapshot,
    base: Arc<Base>,
    changes: Changes,
    checked: Instant,
}
struct Decoration {
    text: String,
    color: Option<Color>,
    hidden: bool,
    conceal: usize,
}

#[derive(Default)]
struct Notes {
    rows: HashMap<usize, Decoration>,
    folds: std::collections::BTreeMap<usize, (usize, Sign)>,
}

#[derive(Default)]
pub(super) struct State {
    notes: std::collections::BTreeMap<(String, u64), Notes>,
    subscribers: HashMap<String, bool>,
    comparisons: [Comparison; 2],
    layers: std::collections::BTreeMap<(String, u64), HashMap<usize, Sign>>,
}
#[derive(Default)]
struct Comparison {
    pending: Option<Receiver<ResultSet>>,
    views: HashMap<u64, ResultSet>,
    waiting: HashMap<u64, (u64, Instant)>,
}

impl State {
    fn decorations(&self, id: u64, row: usize) -> impl Iterator<Item = &Decoration> {
        self.notes
            .iter()
            .filter(move |((_, b), _)| *b == id)
            .filter_map(move |(_, m)| m.rows.get(&row))
    }
    pub fn fold_width(&self, id: u64, width: usize, base: usize) -> usize {
        usize::from(
            base > 0
                && base + 1 < width
                && self
                    .notes
                    .iter()
                    .any(|((_, b), n)| *b == id && !n.folds.is_empty()),
        )
    }
    pub fn paint_fold(&self, out: &mut impl Write, id: u64, row: usize) -> io::Result<()> {
        let marker = self
            .notes
            .iter()
            .filter(|((_, b), _)| *b == id)
            .find_map(|(_, n)| n.folds.get(&row));
        let (glyph, color) = marker.map_or((' ', GUTTER_FG), |(_, m)| (m.glyph, m.color));
        queue!(
            out,
            SetBackgroundColor(GUTTER_BG),
            SetForegroundColor(color),
            Print(glyph),
            ResetColor
        )
    }
    // Skip an entire closed range at once, even in a very large function.
    fn covered(&self, id: u64, row: usize) -> Option<(usize, usize)> {
        self.notes
            .iter()
            .filter(|((_, b), _)| *b == id)
            .find_map(|(_, n)| {
                if let Some((&start, &(end, _))) = n.folds.range(..row).next_back() {
                    if row <= end {
                        return Some((start + 1, end));
                    }
                }
                n.rows.get(&row).filter(|d| d.hidden).map(|_| (row, row))
            })
    }
    pub fn hidden(&self, id: u64, row: usize) -> bool {
        self.covered(id, row).is_some()
    }
    pub fn viewport(&self, id: u64, top: usize, cursor: usize, height: usize) -> Vec<usize> {
        let mut rows = Vec::with_capacity(height);
        let mut row = top;
        while rows.len() < height {
            if let Some((_, end)) = self.covered(id, row) {
                if (row..=end).contains(&cursor) {
                    rows.push(cursor);
                }
                row = end + 1;
            } else {
                rows.push(row);
                row += 1;
            }
        }
        rows
    }
    pub fn step(&self, id: u64, from: usize, count: usize, down: bool, len: usize) -> usize {
        if self.notes.is_empty() {
            return if down {
                from.saturating_add(count).min(len - 1)
            } else {
                from.saturating_sub(count)
            };
        }
        let mut row = from;
        let mut dest = row;
        let mut remaining = count;
        while remaining > 0 {
            if down && row + 1 < len {
                row += 1;
            } else if !down && row > 0 {
                row -= 1;
            } else {
                break;
            }
            if let Some((first, last)) = self.covered(id, row) {
                row = if down {
                    last
                } else if first == 0 {
                    break;
                } else {
                    first
                };
            } else {
                dest = row;
                remaining -= 1;
            }
        }
        dest
    }
    pub fn styled(
        &self,
        id: u64,
        row: usize,
        line: &[char],
        active: bool,
        start: usize,
        width: usize,
    ) -> Option<(Color, String)> {
        let d = self.decorations(id, row).find(|d| d.color.is_some())?;
        let text = if !active && d.conceal > 0 && d.conceal <= line.len() {
            let mut display = line.to_vec();
            display[..d.conceal].fill(' ');
            display[d.conceal - 1] = '•';
            render_line(&display, start, width)
        } else {
            render_line(line, start, width)
        };
        Some((d.color?, text))
    }
    pub fn note(&self, id: u64, row: usize, width: usize) -> String {
        if width < 2 {
            return String::new();
        }
        let mut out = String::new();
        for ((_, buffer), lines) in &self.notes {
            if *buffer == id {
                if let Some(text) = lines
                    .rows
                    .get(&row)
                    .map(|d| &d.text)
                    .filter(|s| !s.is_empty())
                {
                    out.push_str("  ");
                    out.push_str(text);
                }
            }
        }
        if out.is_empty() {
            return out;
        }
        fit_cells(&out, width).trim_end().to_owned()
    }
    pub fn saved(&mut self, id: u64) {
        for comparison in &mut self.comparisons {
            if let Some(view) = comparison.views.get_mut(&id) {
                view.checked = Instant::now() - REFRESH;
            }
            comparison.pending = None;
        }
    }

    pub fn paint(&self, out: &mut impl Write, id: u64, row: usize) -> io::Result<()> {
        if let Some(sign) = self
            .layers
            .iter()
            .rev()
            .filter(|((_, buffer), _)| *buffer == id)
            .find_map(|(_, lines)| lines.get(&row))
        {
            // Reuse the last padding cell after the diagnostic marker.
            queue!(
                out,
                crossterm::cursor::MoveLeft(1),
                SetBackgroundColor(GUTTER_BG),
                SetForegroundColor(sign.color),
                Print(sign.glyph),
                ResetColor
            )?;
        }
        Ok(())
    }
}

impl Editor {
    pub(super) fn gutter(&mut self, action: Table) -> mlua::Result<()> {
        let owner = action.get::<String>("owner")?;
        match action.get::<String>("kind")?.as_str() {
            "decorate" => {
                let id = action.get::<u64>("id")?;
                let mut notes = Notes::default();
                for item in action.get::<Table>("rows")?.sequence_values::<Table>() {
                    let item = item?;
                    let row = item.get::<usize>("row")?.saturating_sub(1);
                    let text = item
                        .get::<String>("text")?
                        .chars()
                        .filter(|ch| !ch.is_control())
                        .take(512)
                        .collect();
                    let color = item
                        .get::<Option<String>>("color")?
                        .map(|s| {
                            number_style::parse_rgb(&s)
                                .map(|[r, g, b]| Color::Rgb { r, g, b })
                                .ok_or_else(|| mlua::Error::external("expected #RRGGBB"))
                        })
                        .transpose()?;
                    if let Some(last) = item.get::<Option<usize>>("fold_end")? {
                        if last <= row + 1
                            || self
                                .buffer_document(id)
                                .is_none_or(|doc| last > doc.lines.len())
                        {
                            return Err(mlua::Error::external("invalid fold range"));
                        }
                        notes
                            .folds
                            .insert(row, (last - 1, sign(item.get("marker")?)?));
                    }
                    notes.rows.insert(
                        row,
                        Decoration {
                            text,
                            color,
                            hidden: item.get::<Option<bool>>("hidden")?.unwrap_or_default(),
                            conceal: item.get::<Option<usize>>("conceal")?.unwrap_or_default(),
                        },
                    );
                }
                let mut previous = None;
                for (&start, &(end, _)) in &notes.folds {
                    if previous.is_some_and(|last| last >= start) {
                        return Err(mlua::Error::external("overlapping folds"));
                    }
                    previous = Some(end);
                }
                self.signs.notes.insert((owner, id), notes);
            }
            "diff" => {
                let head = action.get::<String>("base")? == "head";
                self.signs.subscribers.insert(owner, head);
                self.signs.comparisons[head as usize] = Comparison::default();
            }
            "clear" | "release" => {
                self.signs.notes.retain(|(who, _), _| who != &owner);
                self.signs.layers.retain(|(who, _), _| who != &owner);
                self.signs.subscribers.remove(&owner);
            }
            _ => {
                let id = action.get::<u64>("id")?;
                let mut lines = HashMap::new();
                for item in action.get::<Table>("rows")?.sequence_values::<Table>() {
                    let item = item?;
                    let first = item.get::<usize>("row")?.saturating_sub(1);
                    let end = item
                        .get::<Option<usize>>("last")?
                        .unwrap_or(first.saturating_add(1));
                    let style = sign(item)?;
                    if lines.len().saturating_add(end.saturating_sub(first)) > 50000 {
                        return Err(mlua::Error::external("gutter row limit"));
                    }
                    for row in first..end {
                        lines.insert(row, style);
                    }
                }
                self.signs.layers.insert((owner, id), lines);
            }
        }
        self.repaint_signs();
        Ok(())
    }

    fn repaint_signs(&mut self) {
        self.screen.lines.fill_with(|| None);
        self.screen.window_render.invalidate_all();
    }

    pub(super) fn poll_signs(&mut self) {
        self.signs
            .notes
            .retain(|(_, id), _| self.buffer_ids.contains(id));
        self.signs
            .layers
            .retain(|(_, id), _| self.buffer_ids.contains(id));
        for head in [false, true] {
            if self.signs.subscribers.values().any(|v| *v == head) {
                self.poll_comparison(head);
            } else {
                self.signs.comparisons[head as usize] = Comparison::default();
            }
        }
    }

    fn poll_comparison(&mut self, head: bool) {
        use std::sync::mpsc::TryRecvError;
        let slot = head as usize;
        if let Some(rx) = &self.signs.comparisons[slot].pending {
            let result = rx.try_recv();
            if matches!(result, Err(TryRecvError::Empty)) {
                return;
            }
            self.signs.comparisons[slot].pending = None;
            if let Ok(result) = result {
                let id = result.key.id;
                if let Some(i) = self.buffer_ids.iter().position(|v| *v == id) {
                    let doc = self.slot_doc(i);
                    if doc.revision == result.key.revision
                        && doc.path.as_ref() == Some(&result.key.path)
                    {
                        let changed = self.signs.comparisons[slot]
                            .views
                            .get(&id)
                            .map(|v| &v.changes)
                            != Some(&result.changes);
                        if changed {
                            let lua = self.lua.lua().clone();
                            self.emit_lua("diff", |event| {
                                event.set("base", if head { "head" } else { "index" })?;
                                event.set("id", id)?;
                                event.set(
                                    "hunks",
                                    lua.create_sequence_from(
                                        result.changes.hunks.iter().map(|r| r + 1),
                                    )?,
                                )?;
                                let ranges = lua.create_table()?;
                                let rows = &result.changes.rows;
                                let mut i = 0;
                                while i < rows.len() {
                                    let start = i;
                                    let kind = rows[i];
                                    while i < rows.len() && rows[i] == kind {
                                        i += 1;
                                    }
                                    if let Some(k) = kind {
                                        let t = lua.create_table()?;
                                        t.set("row", start + 1)?;
                                        t.set("last", i)?;
                                        t.set("kind", format!("{k:?}").to_lowercase())?;
                                        ranges.push(t)?;
                                    }
                                }
                                event.set("ranges", ranges)
                            });
                        }
                        self.signs.comparisons[slot].views.insert(id, result);
                        if changed {
                            self.drain_lua_actions();
                        }
                    }
                }
            }
        }
        let visible: Vec<_> = self
            .windows
            .iter()
            .map(|w| w.buffer_id)
            .chain([self.buffer_ids[self.active_slot]])
            .collect();
        self.signs.comparisons[slot]
            .views
            .retain(|id, _| visible.contains(id));
        self.signs.comparisons[slot]
            .waiting
            .retain(|id, _| visible.contains(id));
        for id in visible {
            let Some(i) = self.buffer_ids.iter().position(|v| *v == id) else {
                continue;
            };
            let doc = self.slot_doc(i);
            let Some(path) = doc.path.clone() else {
                continue;
            };
            let revision = doc.revision;
            let previous = self.signs.comparisons[slot]
                .views
                .get(&id)
                .filter(|r| r.key.path == path);
            let cached = previous.filter(|r| r.checked.elapsed() < REFRESH);
            if cached.is_some_and(|r| r.key.revision == revision) {
                continue;
            }
            let base = cached.map(|r| (r.base.clone(), r.checked));
            let wait = self.signs.comparisons[slot]
                .waiting
                .entry(id)
                .or_insert((revision, Instant::now()));
            if wait.0 != revision {
                *wait = (revision, Instant::now());
            }
            if wait.1.elapsed() < Duration::from_millis(140) {
                continue;
            }
            let doc = self.slot_doc(i);
            let text = (doc.lines.len() <= 50000
                && doc.lines.iter().map(Vec::len).sum::<usize>() <= LIMIT)
                .then(|| doc.lsp_text());
            let (tx, rx) = mpsc::channel();
            let key = Snapshot { id, path, revision };
            self.signs.comparisons[slot].pending = Some(rx);
            std::thread::spawn(move || {
                let (base, checked) = base.unwrap_or_else(|| {
                    let data = if text.is_none() {
                        Base::Skip
                    } else {
                        let absolute =
                            std::path::absolute(&key.path).unwrap_or_else(|_| key.path.clone());
                        baseline(&absolute, head).unwrap_or(Base::Skip)
                    };
                    (Arc::new(data), Instant::now())
                });
                let changes = match (&*base, text.as_deref().filter(|s| s.len() <= LIMIT)) {
                    (Base::Blob(old), Some(text)) => compare(old, text),
                    (Base::New, Some(text)) => Changes {
                        rows: vec![Some(Kind::Untracked); text.lines().count().max(1)],
                        hunks: vec![0],
                    },
                    _ => Changes::default(),
                };
                let _ = tx.send(ResultSet {
                    key,
                    base,
                    checked,
                    changes,
                });
            });
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Kind::*;

    #[test]
    fn signs_follow_new_rows_and_deletions_attach_to_the_boundary() {
        assert_eq!(compare("a\nb\n", "a\r\nb\r\n"), Changes::default());
        assert_eq!(
            compare("a\nb\n", "a\nx\ny\n").rows,
            [None, Some(Change), Some(Add)]
        );
        assert_eq!(compare("a\nb\n", "b\n").rows, [Some(TopDelete)]);
        assert_eq!(compare("a\nb\n", "a\n").rows, [Some(Delete)]);
        assert_eq!(compare("a\nb\n", "c\n").rows, [Some(ChangeDelete)]);
        assert_eq!(compare("a\n", "").rows, [Some(TopDelete)]);
        assert_eq!(compare("", "a\nb\n").rows, [Some(Add), Some(Add)]);
    }

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .current_dir(dir)
            .args([
                "-c",
                "user.name=Vimacs Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    }
    fn wait(e: &mut Editor) {
        let start = Instant::now();
        let id = e.buffer_ids[e.active_slot];
        loop {
            e.poll_signs();
            if e.signs.comparisons.iter().any(|c| {
                c.views.get(&id).is_some_and(|v| {
                    v.key.revision == e.doc.revision && v.checked.elapsed() < REFRESH
                })
            }) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(8), "No Git result");
            std::thread::sleep(Duration::from_millis(12));
        }
    }

    #[test]
    fn index_head_unsaved_edits_navigation_and_custom_glyphs() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("nested folder");
        std::fs::create_dir(&dir).unwrap();
        git(tmp.path(), &["init", "-q"]);
        let file = dir.join("a [1].txt");
        std::fs::write(&file, "one\ntwo\nthree\nfour\n").unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-qm", "fixture"]);
        std::fs::write(&file, "one\nchanged\nthree\nfour\n").unwrap();
        git(&dir, &["add", "."]);
        let mut e = Editor::new(Document::open(file).unwrap());
        e.command("lua require('vimacs.gitsigns').setup({add={glyph='+',color='#11CC44'}})");
        e.doc.row = 4;
        e.doc.insert('x');
        wait(&mut e);
        let id = e.buffer_ids[e.active_slot];
        assert_eq!(e.signs.comparisons[0].views[&id].changes.hunks, [4]);
        let mut out = Vec::new();
        e.draw_at(&mut out, 100, 20).unwrap();
        let mut term = vt100::Parser::new(20u16.try_into().unwrap(), 100u16.try_into().unwrap(), 0);
        term.process(&out);
        assert_eq!(term.screen().cell(4, 3).unwrap().contents(), "+");
        e.command("gitsigns head");
        wait(&mut e);
        assert_eq!(e.signs.comparisons[1].views[&id].changes.hunks, [1, 4]);
        for (keys, row) in [(" cp", 1), (" cn", 4), (" cn", 1), ("[c", 4), ("]c", 1)] {
            for ch in keys.chars() {
                e.key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE), 18);
            }
            assert_eq!(e.doc.row, row);
        }
        e.command("gitsigns off");
        assert!(e.signs.subscribers.is_empty());
    }

    #[test]
    fn subscribers_share_work_without_changing_another_owners_base() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("file");
        git(tmp.path(), &["init", "-q"]);
        std::fs::write(&path, "first\n").unwrap();
        git(tmp.path(), &["add", "."]);
        git(tmp.path(), &["commit", "-qm", "fixture"]);
        std::fs::write(&path, "staged\n").unwrap();
        git(tmp.path(), &["add", "."]);
        let mut e = Editor::new(Document::open(path).unwrap());
        e.with_lua(20, |lua| {
            lua.eval(
                r#"
          received={}
          for _,base in ipairs({"index","head"}) do
            vimacs._with_owner(base,function()
              vimacs.diff.watch(base)
              vimacs.hooks.add("diff",base,function(event)
                assert(event.base==base)
                received[base]=#event.hunks
              end)
            end)
          end
        "#,
            )
        })
        .unwrap();
        e.drain_lua_actions();
        let start = Instant::now();
        while e.signs.comparisons.iter().any(|c| c.views.is_empty()) {
            e.poll_signs();
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(15));
        }
        e.lua.eval("assert(received.index==0 and received.head==1); vimacs._with_owner('head',vimacs.ui.clear)").unwrap();
        e.drain_lua_actions();
        e.poll_signs();
        assert_eq!(e.signs.subscribers.len(), 1);
        assert!(!e.signs.comparisons[0].views.is_empty());
        assert!(e.signs.comparisons[1].views.is_empty());
    }

    #[test]
    fn ignored_and_untracked_are_distinguished() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.txt");
        std::fs::write(&path, "hello").unwrap();
        assert!(baseline(&path, false).is_none());
        git(dir.path(), &["init", "-q"]);
        assert!(matches!(baseline(&path, false), Some(Base::New)));
        std::fs::write(dir.path().join(".gitignore"), "sample.txt\n").unwrap();
        assert!(baseline(&path, false).is_none());
    }
}
