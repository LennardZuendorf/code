//! Claude Code: store block in `CLAUDE.md`, hook in `settings.json`, MCP through the CLI.
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use vibe_core::json::{self, Object, Value};
use vibe_core::markers::{Style, hash_bytes};

use super::{Ctx, Mode, shared};
use crate::localstate::Record;
use crate::paths::{Harness, Paths};
use crate::plan::{CliOp, Note, OwnedEdit, PlanItem, Projection, block_item};
use crate::state::{BlockRecord, SettingRecord};
use crate::translate::{Translated, claude as translate_claude};

const INSTRUCTIONS_KEY: &str = "claude:instructions";

/// The key of the `instructionFiles` record in `owned.settings`.
pub const INSTRUCTION_FILES_KEY: &str = "claude:instructionFiles";
/// Claude's built-in plugin that decides which instruction files a session loads.
pub const AGENTS_MD_PLUGIN: &str = "cc-plugin-agents-md@builtin";
/// Where the plugin's `instructionFiles` option lives in a `settings.json`.
pub const INSTRUCTION_FILES_POINTER: &str =
    "/pluginConfigs/cc-plugin-agents-md@builtin/options/instructionFiles";
/// The option value that loads `AGENTS.md` beside `CLAUDE.md`.
pub const INSTRUCTION_FILES_VALUE: &str = "claude-md-and-agents-md";

fn instructions(ctx: &Ctx, h: Harness) -> Projection {
    let Some(text) = &ctx.store.instructions else {
        return Projection::default();
    };
    block_item(
        ctx,
        h,
        INSTRUCTIONS_KEY,
        &ctx.paths.claude_dir.join("CLAUDE.md"),
        Style::Html,
        Some(text),
    )
}

/// The `mcpServers` object of `.claude.json`, read-only. A missing or unusable file counts
/// as empty and adds one note.
fn current_servers(path: &Path, notes: &mut Vec<Note>) -> Vec<(String, Value)> {
    let info = |why: &str| {
        Note::Info(format!(
            "claude: {} {why} \u{2014} treated as empty",
            path.display()
        ))
    };
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            notes.push(info("is missing"));
            return Vec::new();
        }
        Err(_) => {
            notes.push(info("is unreadable"));
            return Vec::new();
        }
    };
    let Ok(doc) = json::parse(&text) else {
        notes.push(info("is not valid JSON"));
        return Vec::new();
    };
    match doc.path(&["mcpServers"]) {
        None => Vec::new(),
        Some(v) => v.as_object().map_or_else(
            || {
                notes.push(info("has a non-object \"mcpServers\""));
                Vec::new()
            },
            |o| o.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
        ),
    }
}

fn edited_note(name: &str) -> Note {
    Note::Kept(format!("claude: {name} edited outside vibe \u{2014} kept"))
}

fn push_cli(p: &mut Projection, op: CliOp) -> usize {
    p.items.push(PlanItem::ClaudeCli { op });
    p.items.len() - 1
}

/// Plans the `claude mcp` calls that bring `.claude.json` in line with `desired`
/// (translated store servers); `desired` empty plans only the removal of owned entries.
fn plan_mcp(ctx: &Ctx, desired: &[(String, Value)], mut p: Projection) -> Projection {
    let owned = &ctx.state.owned.mcp_claude;
    if desired.is_empty() && owned.is_empty() {
        return p;
    }
    let current = current_servers(&ctx.paths.claude_json, &mut p.notes);
    let entry = |n: &str| current.iter().find(|(k, _)| k == n).map(|(_, v)| v);
    let record = |n: &str| owned.iter().find(|(k, _)| k == n).map(|(_, v)| v);
    let drop_owned = |p: &mut Projection, name: &str, at: usize| {
        p.edits.push((
            at,
            OwnedEdit::McpClaude {
                name: name.to_string(),
                canonical: None,
            },
        ));
    };
    let record_new = |p: &mut Projection, name: &str, canonical: &Value, at: usize| {
        p.edits.push((
            at,
            OwnedEdit::McpClaude {
                name: name.to_string(),
                canonical: Some(canonical.clone()),
            },
        ));
    };
    let add = |p: &mut Projection, name: &str, canonical: &Value| {
        let at = push_cli(
            p,
            CliOp::Add {
                name: name.to_string(),
                json: json::to_compact(canonical),
            },
        );
        record_new(p, name, canonical, at);
    };
    for (name, want) in desired {
        match (record(name), entry(name)) {
            (Some(_), None) => {
                add(&mut p, name, want);
                p.notes.push(Note::Info(format!("claude: re-added {name}")));
            }
            (Some(rec), Some(cur)) if !cur.equal_ignoring_order(rec) => {
                p.notes.push(edited_note(name));
            }
            (Some(rec), Some(_)) => {
                if !want.equal_ignoring_order(rec) {
                    push_cli(&mut p, CliOp::Remove { name: name.clone() });
                    add(&mut p, name, want);
                }
            }
            (None, Some(_)) => p.notes.push(Note::Kept(format!("claude's own {name}"))),
            (None, None) => add(&mut p, name, want),
        }
    }
    let wanted: BTreeSet<&str> = desired.iter().map(|(n, _)| n.as_str()).collect();
    for (name, rec) in owned.iter().filter(|(n, _)| !wanted.contains(n.as_str())) {
        match entry(name) {
            None => drop_owned(&mut p, name, usize::MAX),
            Some(cur) if cur.equal_ignoring_order(rec) => {
                let at = push_cli(&mut p, CliOp::Remove { name: name.clone() });
                drop_owned(&mut p, name, at);
            }
            Some(_) => {
                p.notes.push(edited_note(name));
                drop_owned(&mut p, name, usize::MAX);
            }
        }
    }
    p
}

fn mcp(ctx: &Ctx, h: Harness) -> Projection {
    if ctx.mode == Mode::Hook {
        return Projection::default();
    }
    let mut notes = Vec::new();
    let mut desired = Vec::new();
    for s in ctx.store.servers.iter().filter(|s| s.applies_to(h)) {
        match translate_claude(s) {
            Translated::Ok(v) => desired.push((s.name.clone(), v)),
            Translated::Skip(why) => {
                notes.push(Note::Skipped(format!("claude: {} ({why})", s.name)));
            }
        }
    }
    plan_mcp(
        ctx,
        &desired,
        Projection {
            notes,
            ..Projection::default()
        },
    )
}

/// Plans the instructions block and, in `sync` mode, the MCP calls.
pub fn project(ctx: &Ctx, h: Harness) -> Projection {
    let mut p = instructions(ctx, h);
    p.merge(mcp(ctx, h));
    p
}

/// Plans the SessionStart entry in `settings.json`.
pub fn plan_hook_install(ctx: &Ctx, h: Harness) -> Projection {
    shared::hook_install(ctx, h, &ctx.paths.claude_dir.join("settings.json"))
}

fn text_is_empty(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes).trim().is_empty()
}

/// Plans the removal of the store block, the hook entry and the owned MCP servers; files
/// vibe created that end up empty are removed.
pub fn plan_uninstall(ctx: &Ctx, h: Harness) -> Projection {
    let dir = &ctx.paths.claude_dir;
    let removal = block_item(
        ctx,
        h,
        INSTRUCTIONS_KEY,
        &dir.join("CLAUDE.md"),
        Style::Html,
        None,
    );
    let store_block = shared::drop_empty_created(ctx, removal, text_is_empty);
    let mut p = shared::hook_uninstall(ctx, h, &dir.join("settings.json"));
    p.merge(plan_mcp(ctx, &[], Projection::default()));
    p.merge(super::plugin::plan_uninstall(ctx, h));
    p.merge(plan_setting_reversal(ctx, INSTRUCTION_FILES_KEY, false));
    p.merge(plan_block_reversal(ctx, CHECKOUT_PARENT_KEY));
    p.merge(store_block);
    p
}

/// True when `repo`'s `CLAUDE.md` already reaches its `AGENTS.md`: it resolves to the same
/// file, or has a whole-line `@AGENTS.md` / `@./AGENTS.md` import. A repository without a
/// `CLAUDE.md` does not count: Claude's default mode loads its `AGENTS.md` anyway.
pub fn claude_md_reaches_agents(repo: &Path) -> bool {
    let claude = repo.join("CLAUDE.md");
    let agents = repo.join("AGENTS.md");
    if let (Ok(c), Ok(a)) = (fs::canonicalize(&claude), fs::canonicalize(&agents))
        && c == a
    {
        return true;
    }
    fs::read_to_string(&claude).is_ok_and(|text| {
        text.lines()
            .map(str::trim)
            .any(|l| l == "@AGENTS.md" || l == "@./AGENTS.md")
    })
}

fn pointer_segments(pointer: &str) -> Result<Vec<String>, String> {
    let rest = pointer
        .strip_prefix('/')
        .ok_or_else(|| format!("pointer {pointer:?} must start with \"/\""))?;
    Ok(rest
        .split('/')
        .map(|s| s.replace("~1", "/").replace("~0", "~"))
        .collect())
}

/// Reads and parses a settings file for a decision. `Ok(None)` when it does not exist; an
/// unreadable file, invalid JSON or a top level that is not an object is an error.
fn read_settings(file: &Path) -> Result<Option<Object>, String> {
    let text = match fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    json::parse_object_or_empty(&text)
        .map(Some)
        .map_err(|e| format!("{}: {e}", file.display()))
}

/// The value at `pointer` in `file`, read directly (the host CLI has no getter). A value that
/// is not a string comes back as its compact JSON, which never equals a string value.
pub fn current_setting(file: &Path, pointer: &str) -> Result<Option<String>, String> {
    let segs = pointer_segments(pointer)?;
    let keys: Vec<&str> = segs.iter().map(String::as_str).collect();
    let Some(obj) = read_settings(file)? else {
        return Ok(None);
    };
    Ok(Value::Object(obj).path(&keys).map(|v| {
        v.as_str()
            .map_or_else(|| json::to_compact(v), str::to_string)
    }))
}

/// What reversing one owned setting came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Reversal {
    /// The key held the recorded value: it is gone from `bytes`, the emptied parents are
    /// pruned and every other key is kept. `now_empty` is true when nothing is left.
    Removed {
        /// The new content of the file.
        bytes: Vec<u8>,
        /// The document is now `{}`.
        now_empty: bool,
    },
    /// The key holds another value (shown): it is the user's, and stays.
    Edited(String),
    /// The file or the key is not there.
    Absent,
}

/// Reverses a setting vibe wrote: re-reads `file` and removes the key at `pointer` only when
/// it still holds `value`, then prunes parents that became empty. Reads only; the caller
/// writes `bytes` through the executor. A symlink, an unreadable file and invalid JSON are
/// errors, never a skip. Shared by the cloud (`owned.settings`) and local uninstall.
pub fn reverse_setting(file: &Path, pointer: &str, value: &str) -> Result<Reversal, String> {
    let segs = pointer_segments(pointer)?;
    match fs::symlink_metadata(file) {
        Ok(m) if m.file_type().is_symlink() => {
            return Err(format!(
                "{} is a symlink \u{2014} setting not removed",
                file.display()
            ));
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Reversal::Absent),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    }
    let Some(obj) = read_settings(file)? else {
        return Ok(Reversal::Absent);
    };
    let mut doc = Value::Object(obj);
    let keys: Vec<&str> = segs.iter().map(String::as_str).collect();
    match doc.path(&keys) {
        None => return Ok(Reversal::Absent),
        Some(v) if v.as_str() != Some(value) => {
            return Ok(Reversal::Edited(
                v.as_str()
                    .map_or_else(|| json::to_compact(v), str::to_string),
            ));
        }
        Some(_) => {}
    }
    doc.remove_path(&keys);
    for depth in (1..keys.len()).rev() {
        let empty = doc
            .path(&keys[..depth])
            .and_then(Value::as_object)
            .is_some_and(Object::is_empty);
        if !empty {
            break;
        }
        doc.remove_path(&keys[..depth]);
    }
    let now_empty = doc.as_object().is_some_and(Object::is_empty);
    Ok(Reversal::Removed {
        bytes: json::to_pretty(&doc).into_bytes(),
        now_empty,
    })
}

/// Plans the removal of the setting recorded under `key` in `owned.settings`: the file edit
/// (a removal when `remove_emptied` and nothing is left) and the dropped record. An edited
/// value is kept with a note and the record is dropped; a failure to re-read the file is a
/// refusal and keeps the record.
pub fn plan_setting_reversal(ctx: &Ctx, key: &str, remove_emptied: bool) -> Projection {
    let Some(rec) = ctx.state.owned.settings.get(key) else {
        return Projection::default();
    };
    let file = PathBuf::from(&rec.file);
    let forget = OwnedEdit::Setting {
        key: key.to_string(),
        record: None,
    };
    if let Err(e) = ctx.paths.guard_parent(&file) {
        return Projection::refused(Note::Refused(e));
    }
    let mut p = Projection::default();
    match reverse_setting(&file, &rec.pointer, &rec.value) {
        Err(e) => return Projection::refused(Note::Refused(e)),
        Ok(Reversal::Absent) => p.edits.push((usize::MAX, forget)),
        Ok(Reversal::Edited(now)) => {
            p.notes.push(Note::Kept(format!(
                "claude: {} edited outside vibe ({now}) \u{2014} kept in {}",
                rec.pointer.rsplit('/').next().unwrap_or(&rec.pointer),
                file.display()
            )));
            p.edits.push((usize::MAX, forget));
        }
        Ok(Reversal::Removed { bytes, now_empty }) => {
            let show = file.display().to_string();
            p.items.push(if now_empty && remove_emptied {
                PlanItem::FileRemove {
                    harness: Harness::Claude,
                    show,
                    path: file,
                }
            } else {
                PlanItem::FileWrite {
                    harness: Harness::Claude,
                    show,
                    path: file,
                    bytes,
                }
            });
            p.edits.push((0, forget));
        }
    }
    p
}

/// Plans `claude plugin configure` so Claude loads `AGENTS.md` beside `CLAUDE.md` at user
/// scope (a cloud install). `repos` are the vibe repositories the scan found: when every one
/// of them already reaches `AGENTS.md` through a symlink or an import, nothing is set. The
/// current value is read directly from the user's `settings.json`: a different one is the
/// user's and stays. The record is written only after the call succeeded.
pub fn plan_instruction_files(ctx: &Ctx, repos: &[PathBuf]) -> Projection {
    let mut p = Projection::default();
    if !repos.is_empty() && repos.iter().all(|r| claude_md_reaches_agents(r)) {
        p.notes.push(Note::Info(
            "claude: every vibe repo reaches AGENTS.md through CLAUDE.md \u{2014} instructionFiles not set"
                .to_string(),
        ));
        return p;
    }
    let file = ctx.paths.claude_dir.join("settings.json");
    let current = match current_setting(&file, INSTRUCTION_FILES_POINTER) {
        Ok(c) => c,
        Err(e) => {
            p.notes.push(Note::Skipped(format!(
                "claude: instructionFiles not set ({e})"
            )));
            return p;
        }
    };
    let record = ctx.state.owned.settings.get(INSTRUCTION_FILES_KEY);
    match (record, current.as_deref()) {
        (Some(rec), Some(now)) if now == rec.value => return p,
        (None, Some(now)) if now == INSTRUCTION_FILES_VALUE => return p,
        (_, Some(now)) => {
            p.notes.push(Note::Kept(format!(
                "claude: instructionFiles is {now:?} in {} \u{2014} kept",
                file.display()
            )));
            return p;
        }
        (_, None) => {}
    }
    let mut values = Object::new();
    values.insert("instructionFiles", Value::str(INSTRUCTION_FILES_VALUE));
    let at = push_cli(
        &mut p,
        CliOp::Configure {
            plugin: AGENTS_MD_PLUGIN.to_string(),
            values: json::to_compact(&Value::Object(values)),
        },
    );
    p.edits.push((
        at,
        OwnedEdit::Setting {
            key: INSTRUCTION_FILES_KEY.to_string(),
            record: Some(SettingRecord {
                file: file.display().to_string(),
                pointer: INSTRUCTION_FILES_POINTER.to_string(),
                value: INSTRUCTION_FILES_VALUE.to_string(),
            }),
        },
    ));
    p
}

/// The key of the checkout-parent block in `owned.blocks`.
pub const CHECKOUT_PARENT_KEY: &str = "claude:checkout-parent";

fn in_a_repo(dir: &Path) -> bool {
    dir.ancestors().any(crate::hookengine::has_repo_marker)
}

/// Plans the checkout-parent block (D-6, R8): `<cwd>/CLAUDE.md` gets one `@<repo>/AGENTS.md`
/// line per vibe repo, sorted bytewise, when the scan found two or more vibe repos, all in
/// subdirectories, and neither `cwd` nor an ancestor holds `.git` or `.vibe`. Any other run
/// removes a recorded block. A name outside `[A-Za-z0-9._-]` is skipped with a Note, because
/// import syntax ends at whitespace.
///
/// Returns the plan and whether the run writes the block: the block delivers every repo's
/// `AGENTS.md`, so the caller then leaves `instructionFiles` alone.
pub fn plan_checkout_parent(ctx: &Ctx, cwd: &Path, repos: &[PathBuf]) -> (Projection, bool) {
    let subs: Vec<&PathBuf> = repos.iter().filter(|r| r.as_path() != cwd).collect();
    if subs.len() < 2 || subs.len() != repos.len() || in_a_repo(cwd) {
        return (plan_block_reversal(ctx, CHECKOUT_PARENT_KEY), false);
    }
    let mut p = Projection::default();
    let mut names: Vec<String> = Vec::new();
    for r in subs {
        let Some(name) = r.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            p.notes.push(Note::Info(format!(
                "claude: {name} is outside the import name charset \u{2014} not in the checkout-parent block"
            )));
            continue;
        }
        names.push(name.to_string());
    }
    names.sort();
    if names.is_empty() {
        p.merge(plan_block_reversal(ctx, CHECKOUT_PARENT_KEY));
        return (p, false);
    }
    let body: String = names.iter().map(|n| format!("@{n}/AGENTS.md\n")).collect();
    let file = cwd.join("CLAUDE.md");
    let moved = ctx
        .state
        .owned
        .blocks
        .get(CHECKOUT_PARENT_KEY)
        .is_some_and(|r| r.file != file.display().to_string());
    if moved {
        // A block recorded at another file goes first, so none is orphaned.
        let old = plan_block_reversal(ctx, CHECKOUT_PARENT_KEY);
        if old.notes.iter().any(|n| matches!(n, Note::Refused(_))) {
            return (old, false);
        }
        p.merge(old);
    }
    let existed = fs::symlink_metadata(&file).is_ok();
    let block = block_item(
        ctx,
        Harness::Claude,
        CHECKOUT_PARENT_KEY,
        &file,
        Style::Html,
        Some(&body),
    );
    let refused = block.notes.iter().any(|n| matches!(n, Note::Refused(_)));
    let at = if block.items.is_empty() {
        usize::MAX
    } else {
        0
    };
    p.merge(block);
    if refused {
        return (p, false);
    }
    if moved {
        p.edits.push((
            usize::MAX,
            OwnedEdit::Target {
                key: CHECKOUT_PARENT_KEY.to_string(),
                hash: Some(hash_bytes(body.as_bytes())),
            },
        ));
    }
    let shown = file.display().to_string();
    let created = match ctx.state.owned.blocks.get(CHECKOUT_PARENT_KEY) {
        Some(r) if r.file == shown => r.created,
        _ => !existed,
    };
    let record = BlockRecord {
        file: shown,
        hash: hash_bytes(body.as_bytes()),
        created,
    };
    if ctx.state.owned.blocks.get(CHECKOUT_PARENT_KEY) != Some(&record) {
        p.edits.push((
            at,
            OwnedEdit::Block {
                key: CHECKOUT_PARENT_KEY.to_string(),
                record: Some(record),
            },
        ));
    }
    (p, true)
}

/// Plans the removal of the block recorded under `key` in `owned.blocks`: the block leaves
/// the recorded file with every byte outside the markers kept, and the file goes only when
/// vibe created it and it is now empty. The record is dropped with the removal, or when the
/// file or block is already gone; a refusal (symlink, unreadable) keeps it.
pub fn plan_block_reversal(ctx: &Ctx, key: &str) -> Projection {
    let Some(rec) = ctx.state.owned.blocks.get(key) else {
        return Projection::default();
    };
    let file = PathBuf::from(&rec.file);
    let removal = block_item(ctx, Harness::Claude, key, &file, Style::Html, None);
    if removal.notes.iter().any(|n| matches!(n, Note::Refused(_))) {
        return removal;
    }
    let mut p = if rec.created {
        shared::drop_empty_created(ctx, removal, text_is_empty)
    } else {
        removal
    };
    let at = if p.items.is_empty() { usize::MAX } else { 0 };
    p.edits.push((
        at,
        OwnedEdit::Block {
            key: key.to_string(),
            record: None,
        },
    ));
    p
}

/// Plans the repo-scope `instructionFiles` key in `<repo>/.claude/settings.json` by a direct
/// owned-key edit (the plugin CLI writes user scope only). Written only when the repo has a
/// `CLAUDE.md` that does not already reach `AGENTS.md`: with no `CLAUDE.md` the default mode
/// loads `AGENTS.md`, and a symlink or an import would load it twice. A present value is the
/// user's and stays, with a Note. The returned record is the one to keep once the write holds
/// on disk; `created` says vibe made the file.
pub fn plan_local_instruction_files(paths: &Paths, repo: &Path) -> (Projection, Option<Record>) {
    let mut p = Projection::default();
    let none = |p| (p, None);
    if fs::symlink_metadata(repo.join("CLAUDE.md")).is_err() || claude_md_reaches_agents(repo) {
        return none(p);
    }
    let file = repo.join(".claude").join("settings.json");
    if let Err(e) = paths.guard_parent(&file) {
        p.notes.push(Note::Skipped(format!(
            "claude: instructionFiles not set ({e})"
        )));
        return none(p);
    }
    if fs::symlink_metadata(&file).is_ok_and(|m| m.file_type().is_symlink()) {
        p.notes.push(Note::Skipped(format!(
            "claude: instructionFiles not set ({} is a symlink)",
            file.display()
        )));
        return none(p);
    }
    let existing = match read_settings(&file) {
        Ok(o) => o,
        Err(e) => {
            p.notes.push(Note::Skipped(format!(
                "claude: instructionFiles not set ({e})"
            )));
            return none(p);
        }
    };
    let created = existing.is_none();
    let mut doc = Value::Object(existing.unwrap_or_default());
    let segs = pointer_segments(INSTRUCTION_FILES_POINTER).unwrap_or_default();
    let keys: Vec<&str> = segs.iter().map(String::as_str).collect();
    if let Some(now) = doc.path(&keys) {
        if now.as_str() != Some(INSTRUCTION_FILES_VALUE) {
            p.notes.push(Note::Kept(format!(
                "claude: instructionFiles is {} in {} \u{2014} kept",
                json::to_compact(now),
                file.display()
            )));
        }
        return none(p);
    }
    if let Err(e) = doc.set_path(&keys, Value::str(INSTRUCTION_FILES_VALUE)) {
        p.notes.push(Note::Skipped(format!(
            "claude: instructionFiles not set ({}: {e})",
            file.display()
        )));
        return none(p);
    }
    let mut text = json::to_pretty(&doc);
    if !text.ends_with('\n') {
        text.push('\n');
    }
    p.items.push(PlanItem::FileWrite {
        harness: Harness::Claude,
        show: ".claude/settings.json".to_string(),
        path: file,
        bytes: text.into_bytes(),
    });
    let record = Record::setting(
        ".claude/settings.json",
        INSTRUCTION_FILES_POINTER,
        INSTRUCTION_FILES_VALUE,
        created,
    );
    (p, Some(record))
}
