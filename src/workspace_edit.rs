//! Prepare an entire LSP text edit before touching any buffer. A preview
//! owns the original snapshot, so confirmation can never rebase stale ranges.
use super::*;
use serde_json::Value;

pub(super) struct Plan {
    files: Vec<Change>,
    pub rows: Vec<String>,
}

struct Change {
    path: PathBuf,
    slot: Option<(usize, u64, u64)>,
    before: String,
    after: String,
}

fn index(value: &Value) -> Result<usize, String> {
    value
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| "Invalid edit position".into())
}

fn rewrite(
    doc: &Document,
    edits: &[Value],
    encoding: lsp::Encoding,
    rows: &mut Vec<String>,
) -> Result<(String, String), String> {
    let mut before = String::new();
    let mut starts = Vec::new();
    for line in &doc.lines {
        if !starts.is_empty() {
            before.push('\n');
        }
        starts.push(before.len());
        before.extend(line);
    }
    let byte = |pos: &Value| -> Result<usize, String> {
        let row = index(&pos["line"])?;
        let offset = index(&pos["character"])?;
        let line = doc.lines.get(row).ok_or("Edit outside document")?;
        let col = lsp::char_index(line, offset, encoding);
        if lsp::character_offset(line, col, encoding) != offset {
            return Err("Invalid Unicode boundary in edit".into());
        }
        Ok(starts[row] + lsp::character_offset(line, col, lsp::Encoding::Utf8))
    };
    let mut ranges = Vec::new();
    for edit in edits {
        let start = &edit["range"]["start"];
        let end = &edit["range"]["end"];
        let text = edit["newText"].as_str().ok_or("Missing replacement text")?;
        if text.contains('\0') || edit.get("insertTextFormat").is_some() {
            return Err("Unsupported replacement text".into());
        }
        ranges.push((
            byte(start)?,
            byte(end)?,
            index(&start["line"])?,
            normalize_pasted_text(text),
        ));
    }
    // A stable sort preserves the protocol order of insertions at one position.
    ranges.sort_by_key(|r| (r.0, r.1));
    let mut after = String::new();
    let mut cursor = 0;
    for (start, end, line, text) in ranges {
        if start < cursor || start > end {
            return Err("Overlapping or reversed edits".into());
        }
        after.push_str(&before[cursor..start]);
        after.push_str(&text);
        // Keep all affected text accessible, even for multiline refactors.
        for (prefix, part) in [
            (format!("L{} −", line + 1), &before[start..end]),
            ("     +".to_owned(), text.as_str()),
        ] {
            for (i, piece) in part.split('\n').enumerate() {
                let mut chars = piece.chars().peekable();
                let mut marker = if i == 0 { prefix.as_str() } else { "     ↵" };
                loop {
                    if rows.len() >= 20000 {
                        return Err("Edit exceeds preview limits".into());
                    }
                    let chunk: String = chars.by_ref().take(240).collect();
                    rows.push(format!("{marker} {}", code_tools::plain(&chunk, 240)));
                    if chars.peek().is_none() {
                        break;
                    }
                    marker = "     …";
                }
            }
        }
        cursor = end;
    }
    after.push_str(&before[cursor..]);
    Ok((before, after))
}

fn read_target(path: &Path) -> Result<Document, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > 8 * 1024 * 1024 {
        return Err("Expected a regular UTF-8 file up to 8 MiB".into());
    }
    Document::open(path.to_owned()).map_err(|e| e.to_string())
}

impl Plan {
    pub fn prepare(
        e: &Editor,
        root: &Path,
        encoding: lsp::Encoding,
        edit: &Value,
    ) -> Result<Self, String> {
        let mut groups = Vec::new();
        if let Some(changes) = edit["documentChanges"].as_array() {
            for change in changes {
                if change.get("kind").is_some() {
                    return Err("File operations are not supported. No edits applied".into());
                }
                let id = &change["textDocument"];
                let version = if id["version"].is_null() {
                    None
                } else {
                    Some(id["version"].as_i64().ok_or("Invalid document version")?)
                };
                groups.push((
                    id["uri"].as_str().ok_or("Invalid edit URI")?,
                    version,
                    &change["edits"],
                ));
            }
        } else if let Some(changes) = edit["changes"].as_object() {
            groups.extend(
                changes
                    .iter()
                    .map(|(uri, changes)| (uri.as_str(), None, changes)),
            );
        } else {
            return Err("Server returned no text edits".into());
        }
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let origin = e.doc.path.as_deref().ok_or("Missing document path")?;
        let mut plan = Plan {
            files: Vec::new(),
            rows: Vec::new(),
        };
        let mut seen = HashSet::new();
        let mut bytes = 0;
        for (uri, version, edits) in groups {
            let path = lsp::path_from_uri(uri).ok_or("Expected a local file URI")?;
            let path = path.canonicalize().map_err(|err| err.to_string())?;
            if !path.starts_with(&root) || !seen.insert(path.clone()) {
                return Err("Outside workspace or duplicate target. No edits applied".into());
            }
            if version.is_some() && e.lsp.document_version(origin, &path) != version {
                return Err("Stale document version. Request the edit again".into());
            }
            let edits = edits.as_array().ok_or("Expected text edits")?;
            if edits.is_empty() {
                continue;
            }
            if plan.rows.len() + edits.len() * 2 > 20000 || seen.len() > 512 {
                return Err("Edit exceeds preview limits".into());
            }
            let slot = e.named_slot(&path);
            let disk;
            let doc = if let Some(i) = slot {
                e.slot_doc(i)
            } else {
                disk = read_target(&path)?;
                &disk
            };
            let label = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .display()
                .to_string();
            plan.rows.push(format!(
                "{}  ·  {} edits",
                code_tools::plain(&label, 4096),
                edits.len()
            ));
            let (before, after) = rewrite(doc, edits, encoding, &mut plan.rows)?;
            bytes += before.len() + after.len();
            if bytes > 32 * 1024 * 1024 {
                return Err("Workspace edit exceeds 32 MiB".into());
            }
            if before != after {
                plan.files.push(Change {
                    path,
                    slot: slot.map(|i| (i, e.buffer_ids[i], doc.revision)),
                    before,
                    after,
                });
            }
        }
        if plan.files.is_empty() {
            return Err("No changes to apply".into());
        }
        Ok(plan)
    }

    pub fn apply(self, e: &mut Editor) -> Result<usize, String> {
        let mut validated = Vec::new();
        let count = self.files.len();
        // Preflight even the last file before mutating the first one.
        for change in self.files {
            if path_identity(&change.path) != change.path {
                return Err("File moved since preview".into());
            }
            let slot = e.named_slot(&change.path);
            if slot.map(|i| (i, e.buffer_ids[i], e.slot_doc(i).revision)) != change.slot {
                return Err("Buffer changed since preview. No edits applied".into());
            }
            let disk = if slot.is_none() {
                let doc = read_target(&change.path)?;
                if normalize_pasted_text(&doc.lsp_text()) != change.before {
                    return Err("File changed since preview. No edits applied".into());
                }
                Some(doc)
            } else {
                None
            };
            validated.push((slot, disk, change.after));
        }
        for (slot, disk, after) in validated {
            let index = slot.unwrap_or_else(|| {
                let index = e.slots.len();
                e.slots.push(Some(StoredBuffer {
                    doc: disk.unwrap(),
                    undo: Vec::new(),
                    redo: Vec::new(),
                    scroll_row: 0,
                    scroll_col: 0,
                }));
                e.buffer_ids.push(e.next_buffer_id);
                e.next_buffer_id += 1;
                index
            });
            let doc = if index == e.active_slot {
                e.remember();
                &mut e.doc
            } else {
                let stored = e.slots[index].as_mut().unwrap();
                editor_lua::push_snapshot(&mut stored.undo, Snapshot::capture(&stored.doc));
                stored.redo.clear();
                &mut stored.doc
            };
            let lines = after.split('\n').map(|s| s.chars().collect()).collect();
            editor_lua::mutate_document(doc, Some(lines), None, None);
        }
        e.repair_window_buffers();
        e.dismiss_help();
        e.dismiss_completion();
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn unicode_edits_use_negotiated_offsets_and_keep_simultaneous_insert_order() {
        let doc = Document::from_text("🙂a\r\nbc");
        let delta = |start: usize, end: usize, text: &str| {
            json!({
                "range":{"start":{"line":0,"character":start},"end":{"line":0,"character":end}},
                "newText":text
            })
        };
        for (enc, n) in [
            (lsp::Encoding::Utf16, 2),
            (lsp::Encoding::Utf8, 4),
            (lsp::Encoding::Utf32, 1),
        ] {
            let (_, after) = rewrite(
                &doc,
                &[
                    delta(n, n, "1"),
                    delta(n, n, "2"),
                    delta(n, n + 1, "3\r\n4"),
                ],
                enc,
                &mut vec![],
            )
            .unwrap();
            assert_eq!(after, "🙂123\n4\nbc");
        }
        assert!(rewrite(
            &doc,
            &[delta(1, 2, "bad")],
            lsp::Encoding::Utf16,
            &mut vec![]
        )
        .is_err());
    }
}
