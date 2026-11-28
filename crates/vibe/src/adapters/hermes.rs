//! Hermes Agent: shell hooks, the shared skills hub and the store's MCP servers, all in
//! `$HERMES_HOME/config.yaml`.
//!
//! Everything vibe owns sits between `# vibe:<owner>:begin` and `# vibe:<owner>:end` comment
//! markers; every byte outside them is the user's and stays as it was. Hermes loads the file
//! with a YAML loader that keeps the last of two equal keys, so vibe never adds a second
//! `hooks:`, `skills:` or `mcp_servers:`: a section the file has gets its blocks placed right
//! under the existing key (markers sit in column 0, which YAML allows inside any block), and a
//! section it lacks is appended at the end. What cannot be placed safely (flow style, aliases,
//! tabs, document markers) is refused and the file is left alone.
//!
//! The wiring was verified with hermes 0.23.4 (`hermes hooks list|test`, `skills list`,
//! `mcp list`, its own `agent/shell_hooks.py`):
//!
//! | event | vibe hook | notes |
//! |---|---|---|
//! | `pre_llm_call` | `session-start`, then `prompt` | `session-start` answers only on the first turn of a session (`extra.is_first_turn`) with the store's `AGENTS.md` (Hermes reads no global one); `prompt` answers every turn, and on the first also carries the spec router and flow doctrine. Hermes spills one hook's context above 10000 characters, so the two are separate hooks |
//! | `pre_tool_call` | `pre-tool` | matcher `terminal\|write_file\|patch`; exit 2 or `decision: block` blocks; no `fail_closed` (R16), see `item` |
//! | `post_tool_call` | `post-tool` | Hermes ignores the answer: spec validation runs for its side effects only |
//! | `pre_verify` | `stop` | fires only after the agent edited code; `decision: block` means "keep going" |
//!
//! Hermes asks the user to approve each `(event, command)` pair once; vibe never writes that
//! consent (`shell-hooks-allowlist.json`), it says how to give it. Hermes has no project scope
//! for hooks or skills, so `--local` falls back to this global file.
use std::path::{Path, PathBuf};

use vibe_core::markers::{self, Style, begin_line, body_hash, end_line, hash_bytes};

use super::yaml::{Doc, Shape, names};
use super::{Ctx, Mode};
use crate::hooks_json::unquotable;
use crate::paths::{Harness, Paths, Scope};
use crate::plan::{Note, OwnedEdit, PlanItem, Projection, guard_target};
use crate::translate::hermes::{HermesServer, key};
use crate::translate::{Translated, hermes as translate_hermes};

/// The marker owners vibe's blocks can carry, in the order they are placed at the end of a
/// file. The `hermes-hooks-<event>` ones hold the items added to a list the user already has.
pub const OWNERS: [&str; 7] = [
    "hermes-hooks",
    "hermes-hooks-pre_llm_call",
    "hermes-hooks-pre_tool_call",
    "hermes-hooks-post_tool_call",
    "hermes-hooks-pre_verify",
    "hermes-skills",
    "hermes-mcp",
];

const TARGET_KEY: &str = "hermes:config";
const MATCH_ACTIONS: &str = "terminal|write_file|patch";
const MATCH_EDITS: &str = "write_file|patch";
/// Hermes spills a hook's context above this many characters (`hooks.output_spill.max_chars`).
const SPILL_CHARS: usize = 10_000;

/// One hook vibe registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookCommand {
    /// The Hermes event.
    pub event: &'static str,
    /// The `vibe hook` event name.
    pub kind: &'static str,
    /// The exact command string; Hermes keys its consent on it.
    pub command: String,
    /// The tool matcher, for the tool events.
    pub matcher: Option<&'static str>,
}

/// The hooks vibe registers for the binary `bin`, in file order. A path a double-quoted shell
/// word cannot hold is an error.
pub fn hook_commands(bin: &Path) -> Result<Vec<HookCommand>, String> {
    let shown = bin.to_string_lossy();
    if let Some(c) = shown.chars().find(|c| unquotable(*c)) {
        return Err(format!(
            "{shown}: path contains {} and cannot be quoted safely",
            c.escape_debug()
        ));
    }
    let spec: [(&'static str, &'static str, Option<&'static str>); 5] = [
        ("pre_llm_call", "session-start", None),
        ("pre_llm_call", "prompt", None),
        ("pre_tool_call", "pre-tool", Some(MATCH_ACTIONS)),
        ("post_tool_call", "post-tool", Some(MATCH_EDITS)),
        ("pre_verify", "stop", None),
    ];
    Ok(spec
        .into_iter()
        .map(|(event, kind, matcher)| HookCommand {
            event,
            kind,
            command: format!("\"{shown}\" hook {kind} --host hermes"),
            matcher,
        })
        .collect())
}

/// The profile's `config.yaml`.
pub fn config_path(paths: &Paths) -> PathBuf {
    paths.hermes_dir.join("config.yaml")
}

// --- text -------------------------------------------------------------------------------------

fn single_quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn pad(n: usize) -> String {
    " ".repeat(n)
}

/// One hook as list-item lines, the dash at column `at`.
///
/// No hook carries `fail_closed` (ruling R16, D26: hooks fail open). Hermes would block every
/// matched tool call when the vibe binary is moved or deleted; only a proven guard block
/// (exit 2 or `decision: block` from `vibe hook pre-tool`) may stop a call.
fn item(at: usize, h: &HookCommand) -> String {
    let inner = pad(at + 2);
    let mut out = format!("{}- command: {}\n", pad(at), single_quoted(&h.command));
    if let Some(m) = h.matcher {
        out.push_str(&format!("{inner}matcher: {}\n", single_quoted(m)));
    }
    out.push_str(&format!("{inner}timeout: 10\n"));
    out
}

/// `event:` keys at column `at`, each with its list.
fn event_keys(at: usize, unit: usize, cmds: &[&HookCommand]) -> String {
    let mut out = String::new();
    for (event, list) in events_of(cmds) {
        out.push_str(&format!("{}{event}:\n", pad(at)));
        for c in list {
            out.push_str(&item(at + unit, c));
        }
    }
    out
}

fn events_of<'a>(cmds: &[&'a HookCommand]) -> Vec<(&'static str, Vec<&'a HookCommand>)> {
    let mut out: Vec<(&'static str, Vec<&HookCommand>)> = Vec::new();
    for c in cmds {
        match out.iter_mut().find(|(e, _)| *e == c.event) {
            Some((_, list)) => list.push(c),
            None => out.push((c.event, vec![c])),
        }
    }
    out
}

fn server(at: usize, unit: usize, s: &HermesServer) -> String {
    let mut out = format!("{}{}:\n", pad(at), key(&s.name));
    for (field, value) in &s.fields {
        out.push_str(&format!("{}{field}: {value}\n", pad(at + unit)));
    }
    out
}

// --- the merge --------------------------------------------------------------------------------

/// Where a block goes.
enum At {
    /// The end of the file.
    End,
    /// Directly under the key on this line.
    Under(usize),
}

struct Site {
    owner: String,
    at: At,
    body: String,
}

/// What the plan wants in the file.
struct Want {
    hooks: Option<Vec<HookCommand>>,
    /// The skills hub, when there is anything for Hermes to read in it.
    hub: Option<String>,
    home: PathBuf,
    servers: Vec<HermesServer>,
}

/// What the merge decided besides the sites.
struct Merged {
    sites: Vec<Site>,
    kept: Vec<String>,
    owned: Vec<String>,
}

fn unit_of(parent_indent: usize, child: usize) -> usize {
    child.saturating_sub(parent_indent).max(1)
}

fn hooks_sites(doc: &Doc, cmds: &[HookCommand], out: &mut Vec<Site>) -> Result<(), String> {
    let fresh: Vec<&HookCommand> = cmds
        .iter()
        .filter(|c| !doc.text().contains(&c.command))
        .collect();
    if fresh.is_empty() {
        return Ok(());
    }
    let Some(node) = doc.top_key("hooks")? else {
        out.push(Site {
            owner: "hermes-hooks".into(),
            at: At::End,
            body: format!("hooks:\n{}", event_keys(2, 2, &fresh)),
        });
        return Ok(());
    };
    if node.inline {
        return Err(
            "`hooks` is not a block mapping (flow style, null or an alias); make it a block mapping or add the hooks by hand"
                .into(),
        );
    }
    let (indent, keys) = match doc.shape(node).map_err(|e| format!("`hooks` {e}"))? {
        Shape::Empty => {
            out.push(Site {
                owner: "hermes-hooks".into(),
                at: At::Under(node.idx),
                body: event_keys(2, 2, &fresh),
            });
            return Ok(());
        }
        Shape::Seq { .. } => return Err("`hooks` is a list, not a mapping".into()),
        Shape::Map { indent, keys } => (indent, keys),
    };
    let unit = unit_of(node.indent, indent);
    let mut absent: Vec<&HookCommand> = Vec::new();
    for (event, list) in events_of(&fresh) {
        let Some((_, e)) = keys.iter().find(|(k, _)| k == event) else {
            absent.extend(list);
            continue;
        };
        if e.inline {
            return Err(format!(
                "`hooks.{event}` is not a block list (flow style or a scalar); make it a block list or add the hooks by hand"
            ));
        }
        let at = match doc.shape(*e).map_err(|m| format!("`hooks.{event}` {m}"))? {
            Shape::Empty => e.indent + unit,
            Shape::Seq { indent, .. } => indent,
            Shape::Map { .. } => return Err(format!("`hooks.{event}` is a mapping, not a list")),
        };
        out.push(Site {
            owner: format!("hermes-hooks-{event}"),
            at: At::Under(e.idx),
            body: list.iter().map(|c| item(at, c)).collect(),
        });
    }
    if !absent.is_empty() {
        out.push(Site {
            owner: "hermes-hooks".into(),
            at: At::Under(node.idx),
            body: event_keys(indent, unit, &absent),
        });
    }
    Ok(())
}

/// True when the list entry `item` names the hub (`~/...`, absolute, a trailing `/`).
fn is_hub(item: &str, hub: &str, home: &Path) -> bool {
    let item = item.trim_end_matches('/');
    let expanded = match item.strip_prefix("~/") {
        Some(rest) => home.join(rest).display().to_string(),
        None => item.to_string(),
    };
    expanded == hub.trim_end_matches('/')
}

fn skills_sites(doc: &Doc, hub: &str, home: &Path, out: &mut Vec<Site>) -> Result<(), String> {
    let entry = single_quoted(hub);
    let Some(node) = doc.top_key("skills")? else {
        out.push(Site {
            owner: "hermes-skills".into(),
            at: At::End,
            body: format!("skills:\n  external_dirs:\n    - {entry}\n"),
        });
        return Ok(());
    };
    if node.inline {
        return Err("`skills` is not a block mapping (flow style, null or an alias)".into());
    }
    let (indent, keys) = match doc.shape(node).map_err(|e| format!("`skills` {e}"))? {
        Shape::Empty => {
            out.push(Site {
                owner: "hermes-skills".into(),
                at: At::Under(node.idx),
                body: format!("  external_dirs:\n    - {entry}\n"),
            });
            return Ok(());
        }
        Shape::Seq { .. } => return Err("`skills` is a list, not a mapping".into()),
        Shape::Map { indent, keys } => (indent, keys),
    };
    let unit = unit_of(node.indent, indent);
    let Some((_, dirs)) = keys.iter().find(|(k, _)| k == "external_dirs") else {
        out.push(Site {
            owner: "hermes-skills".into(),
            at: At::Under(node.idx),
            body: format!(
                "{}external_dirs:\n{}- {entry}\n",
                pad(indent),
                pad(indent + unit)
            ),
        });
        return Ok(());
    };
    if dirs.inline {
        return Err(
            "`skills.external_dirs` is not a block list (flow style or a scalar); add the hub by hand"
                .into(),
        );
    }
    let (at, listed) = match doc
        .shape(*dirs)
        .map_err(|m| format!("`skills.external_dirs` {m}"))?
    {
        Shape::Empty => (dirs.indent + unit, false),
        Shape::Seq { indent, items } => (indent, items.iter().any(|i| is_hub(i, hub, home))),
        Shape::Map { .. } => return Err("`skills.external_dirs` is a mapping, not a list".into()),
    };
    if !listed {
        out.push(Site {
            owner: "hermes-skills".into(),
            at: At::Under(dirs.idx),
            body: format!("{}- {entry}\n", pad(at)),
        });
    }
    Ok(())
}

fn mcp_sites(doc: &Doc, servers: &[HermesServer], merged: &mut Merged) -> Result<(), String> {
    if servers.is_empty() {
        return Ok(());
    }
    let render = |at: usize, unit: usize, list: &[&HermesServer]| -> String {
        list.iter().map(|s| server(at, unit, s)).collect()
    };
    let all: Vec<&HermesServer> = servers.iter().collect();
    let Some(node) = doc.top_key("mcp_servers")? else {
        merged.sites.push(Site {
            owner: "hermes-mcp".into(),
            at: At::End,
            body: format!("mcp_servers:\n{}", render(2, 2, &all)),
        });
        merged.owned = servers.iter().map(|s| s.name.clone()).collect();
        return Ok(());
    };
    if node.inline {
        return Err("`mcp_servers` is not a block mapping (flow style, null or an alias)".into());
    }
    let (indent, theirs) = match doc.shape(node).map_err(|e| format!("`mcp_servers` {e}"))? {
        Shape::Empty => (2, Vec::new()),
        Shape::Seq { .. } => return Err("`mcp_servers` is a list, not a mapping".into()),
        Shape::Map { indent, keys } => (indent, keys),
    };
    let unit = unit_of(node.indent, indent);
    let taken = names(&theirs);
    let mut mine: Vec<&HermesServer> = Vec::new();
    for s in servers {
        if taken.contains(s.name.as_str()) {
            merged.kept.push(s.name.clone());
        } else {
            mine.push(s);
        }
    }
    if !mine.is_empty() {
        merged.owned = mine.iter().map(|s| s.name.clone()).collect();
        merged.sites.push(Site {
            owner: "hermes-mcp".into(),
            at: At::Under(node.idx),
            body: render(indent, unit, &mine),
        });
    }
    Ok(())
}

fn merge(doc: &Doc, want: &Want) -> Result<Merged, String> {
    let mut merged = Merged {
        sites: Vec::new(),
        kept: Vec::new(),
        owned: Vec::new(),
    };
    let mut sites = Vec::new();
    if let Some(cmds) = &want.hooks {
        hooks_sites(doc, cmds, &mut sites)?;
    }
    if let Some(hub) = &want.hub {
        skills_sites(doc, hub, &want.home, &mut sites)?;
    }
    merged.sites = sites;
    mcp_sites(doc, &want.servers, &mut merged)?;
    Ok(merged)
}

fn eol_of(text: &str) -> &'static str {
    match text.find('\n') {
        Some(i) if text[..i].ends_with('\r') => "\r\n",
        _ => "\n",
    }
}

fn block_text(owner: &str, body: &str, eol: &str) -> String {
    let body = if eol == "\r\n" {
        body.replace('\n', "\r\n")
    } else {
        body.to_string()
    };
    format!(
        "{}{eol}{body}{}{eol}",
        begin_line(Style::Hash, owner, &body_hash(&body)),
        end_line(Style::Hash, owner)
    )
}

/// `text` with every vibe block taken out, last placed first so the blank line that set the
/// blocks off at the end of the file goes with them.
fn without_blocks(text: &str) -> Result<String, String> {
    let mut out = text.to_string();
    for owner in OWNERS.iter().rev() {
        out = markers::remove(&out, Style::Hash, owner).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// The bodies of the vibe blocks in `text`, in [`OWNERS`] order.
fn bodies(text: &str) -> Result<Vec<(String, markers::Block)>, String> {
    let mut out = Vec::new();
    for owner in OWNERS {
        if let Some(b) = markers::find(text, Style::Hash, owner).map_err(|e| e.to_string())? {
            out.push((owner.to_string(), b));
        }
    }
    Ok(out)
}

fn assemble(outside: &str, mut sites: Vec<Site>, eol: &str) -> Result<String, String> {
    if sites.is_empty() {
        return Ok(outside.to_string());
    }
    let mut base = outside.to_string();
    if !base.is_empty() && !base.ends_with('\n') {
        base.push_str(eol);
    }
    let doc = Doc::scan(&base)?;
    let mut inserts: Vec<(usize, String)> = Vec::new();
    let mut tail = String::new();
    sites.sort_by_key(|s| OWNERS.iter().position(|o| *o == s.owner));
    for s in sites {
        let text = block_text(&s.owner, &s.body, eol);
        match s.at {
            At::End => tail.push_str(&text),
            At::Under(idx) => inserts.push((doc.after(idx), text)),
        }
    }
    inserts.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    for (at, text) in inserts {
        base.insert_str(at, &text);
    }
    if !tail.is_empty() {
        if !base.is_empty() {
            base.push_str(eol);
        }
        base.push_str(&tail);
    }
    Ok(base)
}

// --- planning ---------------------------------------------------------------------------------

fn refuse(path: &Path, why: &str) -> Projection {
    Projection::refused(Note::Refused(format!(
        "hermes: {} {why} \u{2014} not written",
        path.display()
    )))
}

/// True when a vibe hooks block is already in the file or recorded in the state.
fn hooks_present(ctx: &Ctx, text: &str) -> bool {
    ctx.state.owned.hooks.contains_key(Harness::Hermes.id())
        || bodies(text)
            .unwrap_or_default()
            .iter()
            .any(|(_, b)| b.body.contains("--host hermes"))
}

fn servers(ctx: &Ctx, notes: &mut Vec<Note>) -> Vec<HermesServer> {
    let mut out = Vec::new();
    for s in ctx
        .store
        .servers
        .iter()
        .filter(|s| s.applies_to(Harness::Hermes))
    {
        match translate_hermes(s) {
            Translated::Ok(v) => out.push(v),
            Translated::Skip(why) => {
                notes.push(Note::Skipped(format!("hermes: {} ({why})", s.name)));
            }
        }
    }
    out
}

/// Plans the whole file: the hooks (when `with_hooks`), the hub and the servers. One plan per
/// run: two plans for one file would each start from the same bytes and the later write win.
fn plan(ctx: &Ctx, with_hooks: Option<bool>) -> Projection {
    let path = config_path(ctx.paths);
    let current = match guard_target(ctx.paths, &path) {
        Ok(c) => c,
        Err(n) => return Projection::refused(n),
    };
    let text = current.clone().unwrap_or_default();
    let outside = match without_blocks(&text) {
        Ok(o) => o,
        Err(e) => return refuse(&path, &format!("has broken vibe markers ({e})")),
    };
    let hooks = if with_hooks.unwrap_or_else(|| hooks_present(ctx, &text)) {
        match hook_commands(ctx.vibe_bin) {
            Ok(c) => Some(c),
            Err(e) => return Projection::refused(Note::Refused(format!("hermes: {e}"))),
        }
    } else {
        None
    };
    let mut notes = Vec::new();
    let want = Want {
        hooks: hooks.clone(),
        // An install always lists the hub; a sync lists it once the store has skills to link.
        hub: (hooks.is_some() || !ctx.store.skills.is_empty())
            .then(|| ctx.paths.agents_skills.display().to_string()),
        home: ctx.paths.home.clone(),
        servers: servers(ctx, &mut notes),
    };
    let doc = match Doc::scan(&outside) {
        Ok(d) => d,
        Err(e) => return refuse(&path, &e),
    };
    let merged = match merge(&doc, &want) {
        Ok(m) => m,
        Err(e) => return refuse(&path, &format!("cannot take vibe's blocks: {e}")),
    };
    for name in &merged.kept {
        notes.push(Note::Kept(format!("hermes's own {name}")));
    }
    let eol = eol_of(&text);
    let next = match assemble(&outside, merged.sites, eol) {
        Ok(n) => n,
        Err(e) => return refuse(&path, &format!("cannot take vibe's blocks: {e}")),
    };
    let existing = bodies(&text).unwrap_or_default();
    if existing.iter().any(|(_, b)| !markers::intact(b)) && next != text {
        notes.push(Note::Info(format!(
            "hermes: {} edited inside the vibe block \u{2014} replaced",
            path.display()
        )));
    }
    let hash = bodies(&next).ok().filter(|b| !b.is_empty()).map(|b| {
        let all: String = b.iter().map(|(_, b)| b.body.as_str()).collect();
        hash_bytes(all.as_bytes())
    });
    let mut p = Projection {
        notes,
        ..Projection::default()
    };
    let at = if next == text {
        usize::MAX
    } else {
        p.items.push(PlanItem::FileWrite {
            harness: Harness::Hermes,
            show: path.display().to_string(),
            path: path.clone(),
            bytes: next.into_bytes(),
        });
        if current.is_none() {
            p.edits.push((
                0,
                OwnedEdit::Created {
                    path: path.display().to_string(),
                },
            ));
        }
        0
    };
    state_edits(ctx, &mut p, at, hooks.as_deref(), merged.owned, hash);
    p
}

fn state_edits(
    ctx: &Ctx,
    p: &mut Projection,
    at: usize,
    hooks: Option<&[HookCommand]>,
    owned: Vec<String>,
    hash: Option<String>,
) {
    let id = Harness::Hermes.id();
    if let Some(guard) = hooks.and_then(|h| h.iter().find(|c| c.kind == "pre-tool"))
        && ctx.state.owned.hooks.get(id) != Some(&guard.command)
    {
        p.edits.push((
            at,
            OwnedEdit::Hook {
                harness: Harness::Hermes,
                command: Some(guard.command.clone()),
            },
        ));
    }
    let mut owned = owned;
    owned.sort();
    let recorded = ctx
        .state
        .owned
        .mcp_names
        .get(id)
        .cloned()
        .unwrap_or_default();
    if recorded != owned {
        p.edits.push((
            at,
            OwnedEdit::McpNames {
                harness: Harness::Hermes,
                names: owned,
            },
        ));
    }
    if ctx.state.targets.get(TARGET_KEY) != hash.as_ref() {
        p.edits.push((
            at,
            OwnedEdit::Target {
                key: TARGET_KEY.into(),
                hash,
            },
        ));
    }
}

/// Plans the skills hub and the store's servers for `vibe sync` and the session hook, and keeps
/// an installed hooks block current (the binary may have moved). Hooks are never added here;
/// `vibe install` adds them, and in the same run plans everything itself.
pub fn project(ctx: &Ctx, _h: Harness) -> Projection {
    if ctx.mode == Mode::Install {
        return Projection::default();
    }
    plan(ctx, None)
}

/// Plans everything for `vibe install`: the hooks, the hub and the servers, with the notes the
/// user needs. Hermes has no project scope, so a local install is the global one.
pub fn plan_install(ctx: &Ctx, scope: &Scope) -> Projection {
    let mut p = plan(ctx, Some(true));
    if p.notes.iter().any(|n| matches!(n, Note::Refused(_))) {
        return p;
    }
    if matches!(scope, Scope::Local(_)) {
        p.notes.push(Note::Info(
            "hermes: no project scope (hooks and skills are per profile) \u{2014} installed in the global config instead"
                .into(),
        ));
    }
    if !p.items.is_empty()
        && let Ok(cmds) = hook_commands(ctx.vibe_bin)
    {
        let example = cmds
            .iter()
            .find(|c| c.kind == "pre-tool")
            .map_or("", |c| c.command.as_str());
        p.notes.push(Note::Info(format!(
            "hermes: approve the new shell hooks on first use (accept the prompt in `hermes chat`, or start Hermes once with `--accept-hooks`); vibe never edits shell-hooks-allowlist.json. Check with `hermes hooks list`. Example: {example}"
        )));
    }
    if let Some(text) = &ctx.store.instructions
        && text.chars().count() > SPILL_CHARS
    {
        p.notes.push(Note::Info(format!(
            "hermes: the store's AGENTS.md has {} characters; Hermes spills hook context above {SPILL_CHARS} (hooks.output_spill.max_chars) to a file and keeps a short preview",
            text.chars().count()
        )));
    }
    p
}

/// Plans the removal of every vibe block and the records; a file vibe created that ends up
/// empty is removed.
pub fn plan_uninstall(ctx: &Ctx, _h: Harness) -> Projection {
    let id = Harness::Hermes.id();
    let path = config_path(ctx.paths);
    let current = match guard_target(ctx.paths, &path) {
        Ok(c) => c,
        Err(n) => return Projection::refused(n),
    };
    let mut p = Projection::default();
    let mut at = usize::MAX;
    if let Some(text) = &current {
        let next = match without_blocks(text) {
            Ok(n) => n,
            Err(e) => return refuse(&path, &format!("has broken vibe markers ({e})")),
        };
        if next != *text {
            let shown = path.display().to_string();
            let created = ctx.state.owned.created.contains(&shown);
            p.items.push(if created && next.trim().is_empty() {
                PlanItem::FileRemove {
                    harness: Harness::Hermes,
                    show: shown,
                    path: path.clone(),
                }
            } else {
                PlanItem::FileWrite {
                    harness: Harness::Hermes,
                    show: shown,
                    path: path.clone(),
                    bytes: next.into_bytes(),
                }
            });
            at = 0;
        }
    }
    if ctx.state.owned.hooks.contains_key(id) {
        p.edits.push((
            at,
            OwnedEdit::Hook {
                harness: Harness::Hermes,
                command: None,
            },
        ));
    }
    if ctx.state.owned.mcp_names.contains_key(id) {
        p.edits.push((
            at,
            OwnedEdit::McpNames {
                harness: Harness::Hermes,
                names: Vec::new(),
            },
        ));
    }
    if ctx.state.targets.contains_key(TARGET_KEY) {
        p.edits.push((
            at,
            OwnedEdit::Target {
                key: TARGET_KEY.into(),
                hash: None,
            },
        ));
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_a_command_doubles_single_quotes() {
        assert_eq!(single_quoted("a'b"), "'a''b'");
    }
}
