//! The host-neutral hook engine behind `vibe hook <event> --host <id>`.
//!
//! One entry per event. It normalizes the host's stdin into an [`Event`], runs the owners in
//! the D25 order, and renders the combined [`Verdict`] in the host's own output format:
//!
//! - pre-tool: the spec guard, then the flow guard; any block wins.
//! - stop: the flow stop gate, then spec validation. A stop that already blocked once
//!   (`stop_active`) never blocks again.
//! - session-start: the store re-projection notice, the spec router, then the flow content.
//!   Hermes has no global `AGENTS.md`: its session-start hook (the first `pre_llm_call` of a
//!   session) carries the store's instructions alone, and the first turn's prompt hook
//!   carries the spec router and the flow content. Hermes spills one hook's context above
//!   10000 characters, so the two travel in separate hooks.
//! - post-tool: spec validation, then acceptance context for a completed Claude delegate.
//! - prompt: the flow content.
//!
//! At a checkout parent (a root with neither `.git` nor `.vibe`) the engine picks roots itself:
//! a tool hook uses the repo holding its target; prompt, session-start and stop run once per
//! child repo whose cursor is not idle, each answer under a `[<dir>]` heading.
//!
//! Hooks fail open: input the engine cannot read, an owner that panics, or an owner answer it
//! cannot prove is a block all end as exit 0 with no output (D26).
mod event;
mod render;

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

pub use event::{Event, Kind, parse};
pub use render::{Rendered, Verdict, render, render_full};

use crate::paths::{Harness, Paths};

/// The largest store `AGENTS.md` the hook injects; a bigger file is left out and named.
const MAX_INSTRUCTIONS: u64 = 256 * 1024;

/// An owner's answer: its verdict, plus the diagnostics it wrote to stderr.
struct Owned {
    verdict: Verdict,
    diag: String,
}

impl Owned {
    /// Reads an owner's exit code and streams: exit 2 is a proven block carrying the stderr
    /// text; any other exit is a pass, its stderr kept as diagnostics.
    fn from_exit(code: u8, context: Option<String>, stderr: &str) -> Owned {
        if code == 2 {
            let reason = stderr.trim();
            let reason = if reason.is_empty() { "blocked" } else { reason };
            return Owned {
                verdict: Verdict::Block(reason.to_string()),
                diag: String::new(),
            };
        }
        Owned {
            verdict: context.map_or(Verdict::Pass, Verdict::Context),
            diag: stderr.to_string(),
        }
    }
}

/// Combines verdicts: the first block wins; otherwise the contexts join, in order.
pub fn merge(parts: impl IntoIterator<Item = Verdict>) -> Verdict {
    let mut context: Vec<String> = Vec::new();
    for part in parts {
        match part {
            Verdict::Block(reason) => return Verdict::Block(reason),
            Verdict::Context(text) => context.push(text),
            Verdict::Pass => {}
        }
    }
    if context.is_empty() {
        Verdict::Pass
    } else {
        Verdict::Context(context.join("\n\n"))
    }
}

/// The model-facing text in a Claude-shaped owner answer (`{}` and anything else: none).
fn context_text(stdout: &[u8]) -> Option<String> {
    let doc: Value = serde_json::from_slice(stdout).ok()?;
    [
        "/hookSpecificOutput/additionalContext",
        "/additional_context",
        "/additionalContext",
        "/systemMessage",
    ]
    .into_iter()
    .find_map(|p| doc.pointer(p).and_then(Value::as_str))
    .filter(|t| !t.is_empty())
    .map(str::to_string)
}

fn absolute(cwd: &Path) -> PathBuf {
    if cwd.is_absolute() {
        return cwd.to_path_buf();
    }
    std::env::current_dir().map_or_else(|_| cwd.to_path_buf(), |here| here.join(cwd))
}

// --- the owners ------------------------------------------------------------------------------

/// The most child repos a checkout parent fans out to.
const MAX_CHILDREN: usize = 16;

/// True when `dir` is itself a repo root: it holds `.git`, `.vibe`, the legacy `.agents/flow`
/// or the legacy cursor `.agents/skills/vibe/state.json`.
pub fn has_repo_marker(dir: &Path) -> bool {
    dir.join(".git").exists()
        || dir.join(".vibe").exists()
        || dir.join(".agents/flow").exists()
        || dir.join(".agents/skills/vibe/state.json").exists()
}

/// Every immediate, non-symlink child repo of `root`, sorted bytewise, uncapped. `None` when
/// `root` is a repo itself or has no child repo.
fn all_child_repos(root: &Path) -> Option<Vec<PathBuf>> {
    if has_repo_marker(root) {
        return None;
    }
    let mut repos: Vec<(OsString, PathBuf)> = std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .map(|entry| (entry.file_name(), entry.path()))
        .filter(|(_, dir)| has_repo_marker(dir))
        .collect();
    if repos.is_empty() {
        return None;
    }
    repos.sort_by(|a, b| a.0.as_encoded_bytes().cmp(b.0.as_encoded_bytes()));
    Some(repos.into_iter().map(|(_, dir)| dir).collect())
}

/// The one stderr line a cap adds.
fn cap_note(root: &Path, found: usize) -> Option<String> {
    (found > MAX_CHILDREN).then(|| {
        format!(
            "vibe hook: {} has {found} repos \u{2014} using the first {MAX_CHILDREN}\n",
            root.display()
        )
    })
}

/// The child repos of `root` when it is a checkout parent: its immediate, non-symlink
/// subdirectories that are repo roots (see [`has_repo_marker`]), sorted bytewise and capped at
/// 16, with the one stderr line a cap adds. `None` when `root` is a repo itself, or has no
/// child repo: then nothing about the hook changes.
pub fn child_repos(root: &Path) -> Option<(Vec<PathBuf>, Option<String>)> {
    let mut repos = all_child_repos(root)?;
    let note = cap_note(root, repos.len());
    repos.truncate(MAX_CHILDREN);
    Some((repos, note))
}

/// The child repos of the root today's resolution picks for `event`: every one for routing a
/// tool target, and the capped list for fan-out, with the cap note.
fn event_children(event: &Event) -> Option<(Vec<PathBuf>, Vec<PathBuf>, Option<String>)> {
    let root = flow_paths(event, None).root().to_path_buf();
    let all = all_child_repos(&root)?;
    let note = cap_note(&root, all.len());
    let capped = all.iter().take(MAX_CHILDREN).cloned().collect();
    Some((all, capped, note))
}

/// `path` with `.` and `..` folded away, text only: `a/../b` becomes `b` whatever `a` is.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Where the OS would land for `path`: every existing symlink on the way is followed
/// (dangling ones too) and `..` steps up from where the link led. A component that does not
/// exist is kept as written. A link loop stops the walk with the rest as written.
fn resolved(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    let mut todo: VecDeque<OsString> = VecDeque::new();
    let mut hops = 0;
    let feed = |todo: &mut VecDeque<OsString>, path: &Path| {
        for part in path.components().rev() {
            todo.push_front(part.as_os_str().to_owned());
        }
    };
    feed(&mut todo, path);
    while let Some(part) = todo.pop_front() {
        let part_path = Path::new(&part);
        match part_path.components().next() {
            Some(Component::RootDir | Component::Prefix(_)) => out = PathBuf::from(&part),
            Some(Component::CurDir) | None => {}
            Some(Component::ParentDir) => {
                out.pop();
            }
            Some(Component::Normal(name)) => {
                let next = out.join(name);
                let link = std::fs::symlink_metadata(&next)
                    .is_ok_and(|m| m.file_type().is_symlink())
                    .then(|| std::fs::read_link(&next).ok())
                    .flatten();
                match link {
                    Some(to) if hops < 40 => {
                        hops += 1;
                        feed(&mut todo, &to);
                    }
                    _ => out = next,
                }
            }
        }
    }
    out
}

/// The key of a file tool's target, in the order the owners read them.
fn target_key(event: &Event) -> Option<(&'static str, String)> {
    ["file_path", "notebook_path"].into_iter().find_map(|key| {
        let text = event.tool_input.get(key)?.as_str()?;
        (!text.is_empty()).then(|| (key, text.to_string()))
    })
}

/// Where a tool target may be judged: a child repo with the target spelled under that repo's
/// own path, or `None` for the resolved root.
type Route = (Option<PathBuf>, PathBuf);

/// The routes a file tool's target can take. The target is read three ways: with `..` folded
/// away as text, as the OS would resolve it, and with `..` folded first and then resolved. Each
/// way that lands in a child repo is a route there, spelled under that repo's own path so its
/// owners can strip the root; a way that lands outside every child is a route to the resolved
/// root. `children` is every child repo, not the fan-out cap.
fn target_routes(children: &[PathBuf], event: &Event) -> Vec<Route> {
    let Some((_, target)) = target_key(event) else {
        return vec![(None, PathBuf::new())];
    };
    let raw = absolute_in(&event.cwd, Path::new(&target));
    let folded = lexical(&raw);
    let ways = [folded.clone(), resolved(&raw), resolved(&folded)];
    let real: Vec<PathBuf> = children.iter().map(|c| resolved(c)).collect();
    let mut routes: Vec<Route> = Vec::new();
    for way in ways {
        let hit = children.iter().zip(&real).find_map(|(child, real)| {
            [child, real].into_iter().find_map(|base| {
                way.strip_prefix(base)
                    .ok()
                    .map(|rest| (child.clone(), child.join(rest)))
            })
        });
        let route = match hit {
            Some((child, spelled)) => (Some(child), spelled),
            None => (None, PathBuf::new()),
        };
        if !routes.contains(&route) {
            routes.push(route);
        }
    }
    routes
}

fn absolute_in(cwd: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        absolute(cwd).join(path)
    }
}

/// Runs one `vibe-spec hook <sub>` over the owner payload. With `root`, the owner sees that
/// repo as its project: `CLAUDE_PROJECT_DIR` names it.
fn spec(host: Harness, event: &Event, sub: &str, payload: &[u8], root: Option<&Path>) -> Owned {
    let mut env: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    if let Some(root) = root {
        env.insert(
            OsString::from("CLAUDE_PROJECT_DIR"),
            root.as_os_str().to_owned(),
        );
    }
    let runtime = vibe_spec::Runtime {
        cwd: absolute(&event.cwd),
        env,
    };
    let argv = [
        OsString::from("vibe-spec"),
        OsString::from("hook"),
        OsString::from(sub),
    ];
    let mut input: &[u8] = payload;
    let out = if host == Harness::Codex && sub == "guard" {
        let exe = std::env::current_exe().ok().map(|exe| {
            std::env::args_os()
                .next()
                .map(PathBuf::from)
                .filter(|path| {
                    path.is_absolute()
                        && std::fs::canonicalize(path).ok() == std::fs::canonicalize(&exe).ok()
                })
                .unwrap_or(exe)
        });
        let embedded = exe
            .as_deref()
            .and_then(Path::to_str)
            .zip(crate::payload::embedded_spec_skill());
        vibe_spec::run_codex_guard(&runtime, payload, embedded)
    } else {
        vibe_spec::run_cli(&argv, &runtime, &mut input)
    };
    Owned::from_exit(
        out.exit,
        context_text(&out.stdout),
        &String::from_utf8_lossy(&out.stderr),
    )
}

fn flow_paths(event: &Event, root: Option<&Path>) -> vibe_flow::paths::FlowPaths {
    vibe_flow::paths::FlowPaths::resolve(
        root,
        None,
        &absolute(&event.cwd),
        &vibe_flow::paths::Process,
    )
    .with_embedded(crate::payload::flow_embedding())
}

fn flow_owned(out: vibe_flow::cmd::Outcome) -> Owned {
    Owned::from_exit(out.code, None, &out.stderr)
}

/// A flow owner whose answer is plain model-facing text on stdout (the context hooks):
/// text is context, silence is a pass. These hooks never block, so exit 2 is not read as one.
fn flow_context(out: vibe_flow::cmd::Outcome) -> Owned {
    let text = out.stdout.trim_end();
    Owned {
        verdict: if text.is_empty() || out.code == 2 {
            Verdict::Pass
        } else {
            Verdict::Context(text.to_string())
        },
        diag: out.stderr,
    }
}

/// The flow's prompt content: the level line, the orders on a moved cursor, the warnings
/// relay and the drift nudge. Empty in a repo without flow.
fn flow_prompt(event: &Event, payload: &[u8], root: Option<&Path>) -> Owned {
    flow_context(vibe_flow::hook::prompt(&flow_paths(event, root), payload))
}

/// The flow's session-start content: the doctrine and the `session-start` channel, or only a
/// staleness line on a resumed session. Empty in a repo without flow.
fn flow_session_start(event: &Event, payload: &[u8], root: Option<&Path>) -> Owned {
    flow_context(vibe_flow::hook::session_start(
        &flow_paths(event, root),
        payload,
    ))
}

/// What the store's `AGENTS.md` is introduced with in the first-turn context; `vibe doctor`
/// counts it against Hermes's spill limit.
pub const INSTRUCTIONS_PREFIX: &str = "Global instructions (the vibe store's AGENTS.md):\n\n";

/// The store's `AGENTS.md` as model-facing context: Hermes reads no global `AGENTS.md`, so the
/// first turn of a session carries it. Read at hook time, so an edited store applies at once.
/// Silent when the store has none, or when it cannot be read.
fn store_instructions() -> Owned {
    let pass = |diag: String| Owned {
        verdict: Verdict::Pass,
        diag,
    };
    let Ok(paths) = Paths::from_env(&vibe_core::dirs::Env::from_process()) else {
        return pass(String::new());
    };
    let file = paths.store_agents();
    let Ok(meta) = std::fs::metadata(&file) else {
        return pass(String::new());
    };
    if !meta.is_file() {
        return pass(String::new());
    }
    if meta.len() > MAX_INSTRUCTIONS {
        return pass(format!(
            "vibe hook: {} is larger than {MAX_INSTRUCTIONS} bytes \u{2014} not injected\n",
            file.display()
        ));
    }
    match std::fs::read_to_string(&file) {
        Ok(text) if !text.trim().is_empty() => Owned {
            verdict: Verdict::Context(format!("{INSTRUCTIONS_PREFIX}{}", text.trim_end())),
            diag: String::new(),
        },
        Ok(_) => pass(String::new()),
        Err(e) => pass(format!(
            "vibe hook: {}: {e} \u{2014} skipped\n",
            file.display()
        )),
    }
}

/// The pre-tool owners for one event.
fn pre_tool_owners(
    host: Harness,
    event: &Event,
    payload: &[u8],
    root: Option<&Path>,
) -> (Verdict, String) {
    chain(vec![
        Box::new(|| spec(host, event, "guard", payload, root)),
        Box::new(|| {
            let paths = flow_paths(event, root);
            flow_owned(if host == Harness::Claude {
                vibe_flow::hook::guard(&paths, payload)
            } else {
                vibe_flow::hook::guard_as(&paths, payload, None)
            })
        }),
    ])
}

/// The pre-tool decision. A patch (Hermes V4A `patch`, OpenCode/OMP patches, Codex `apply_patch`,
/// Droid `ApplyPatch`) can name several files in one call, and the event carries one target:
/// each file is judged on its own and any block wins.
fn pre_tool(
    host: Harness,
    event: &Event,
    stdin: &[u8],
    payload: &[u8],
    children: Option<&[PathBuf]>,
) -> (Verdict, String) {
    per_file(host, event, stdin, payload, children, pre_tool_owners)
}

/// A tool-event owner chain; `root` overrides the flow and spec root.
type Owners = fn(Harness, &Event, &[u8], Option<&Path>) -> (Verdict, String);

/// Runs `owners` on `event`. At a checkout parent each route of the target is judged on its
/// own and the strictest verdict stands (block, then context, then pass): a child repo's route
/// makes the event's cwd and the owners' root that repo and spells the target under it; a
/// route outside every child, or no target, keeps today's root.
fn targeted(
    host: Harness,
    event: &Event,
    payload: &[u8],
    children: Option<&[PathBuf]>,
    owners: Owners,
) -> (Verdict, String) {
    let Some(children) = children else {
        return owners(host, event, payload, None);
    };
    let mut verdicts = Vec::new();
    let mut diag = String::new();
    for (child, spelled) in target_routes(children, event) {
        let (verdict, d) = match child {
            Some(child) => {
                let mut one = event.clone();
                one.cwd.clone_from(&child);
                if let (Some((key, _)), Value::Object(map)) =
                    (target_key(event), &mut one.tool_input)
                {
                    map.insert(
                        key.into(),
                        Value::String(spelled.to_string_lossy().into_owned()),
                    );
                }
                let payload = one.owner_payload(payload);
                owners(host, &one, &payload, Some(&child))
            }
            None => owners(host, event, payload, None),
        };
        diag.push_str(&d);
        verdicts.push(verdict);
    }
    (merge(verdicts), diag)
}

/// Runs `owners` once on `event`, or once per file of a patch with that file as the target.
/// `children` is every child repo of a checkout parent, for routing the target.
fn per_file(
    host: Harness,
    event: &Event,
    stdin: &[u8],
    payload: &[u8],
    children: Option<&[PathBuf]>,
    owners: Owners,
) -> (Verdict, String) {
    let files = event::event_patch_files(host, event);
    if files.is_empty() {
        return targeted(host, event, payload, children, owners);
    }
    let mut verdicts = Vec::new();
    let mut diag = String::new();
    for file in files {
        let mut one = event.clone();
        one.tool = event::owner_tool(host, event.tool.as_deref());
        if let Value::Object(map) = &mut one.tool_input {
            map.insert("file_path".into(), Value::String(file));
        }
        let (verdict, d) = targeted(host, &one, &one.owner_payload(stdin), children, owners);
        diag.push_str(&d);
        let blocked = matches!(verdict, Verdict::Block(_));
        verdicts.push(verdict);
        if blocked {
            break;
        }
    }
    (merge(verdicts), diag)
}

fn post_tool_owners(
    host: Harness,
    event: &Event,
    payload: &[u8],
    root: Option<&Path>,
) -> (Verdict, String) {
    chain(vec![Box::new(|| {
        spec(host, event, "validate", payload, root)
    })])
}

/// The store re-projection of `vibe hook session-start`: the notice line, when there is one.
fn reprojection() -> (Option<String>, String) {
    match crate::cmd::hook::reprojection_notice() {
        Ok(notice) => (notice, String::new()),
        Err(cause) => (
            None,
            format!(
                "vibe hook: {} \u{2014} skipped\n",
                crate::cmd::common::one_line(&cause)
            ),
        ),
    }
}

/// Runs the owners in order, stopping at the first block.
fn chain(owners: Vec<Box<dyn FnOnce() -> Owned + '_>>) -> (Verdict, String) {
    let mut verdicts = Vec::new();
    let mut diag = String::new();
    for owner in owners {
        let owned = owner();
        diag.push_str(&owned.diag);
        let blocked = matches!(owned.verdict, Verdict::Block(_));
        verdicts.push(owned.verdict);
        if blocked {
            break;
        }
    }
    (merge(verdicts), diag)
}

/// The verdict and diagnostics of the context and stop owners for one repo (`root`), or for the
/// resolved root when `root` is `None`.
fn repo_owners(
    host: Harness,
    kind: Kind,
    event: &Event,
    payload: &[u8],
    root: Option<&Path>,
) -> (Verdict, String) {
    match kind {
        Kind::Stop if event.stop_active => chain(vec![Box::new(|| {
            spec(host, event, "validate", payload, root)
        })]),
        Kind::Stop => chain(vec![
            Box::new(|| flow_owned(vibe_flow::hook::stop(&flow_paths(event, root), payload))),
            Box::new(|| spec(host, event, "validate", payload, root)),
        ]),
        Kind::Prompt if host == Harness::Hermes && event.first_turn => chain(vec![
            Box::new(|| spec(host, event, "session-start", payload, root)),
            Box::new(|| flow_session_start(event, payload, root)),
            Box::new(|| flow_prompt(event, payload, root)),
        ]),
        Kind::Prompt => chain(vec![Box::new(|| flow_prompt(event, payload, root))]),
        Kind::SessionStart => chain(vec![
            Box::new(|| spec(host, event, "session-start", payload, root)),
            Box::new(|| flow_session_start(event, payload, root)),
        ]),
        Kind::PreTool | Kind::PostTool => (Verdict::Pass, String::new()),
    }
}

/// At a checkout parent: today's owners once per child that is not idle, each answer under a
/// `[<dir>]` heading. Only an absent cursor or one that reads `idle` is skipped; a present
/// cursor the flow cannot read runs the owners, which report it. Every child that blocks is named: the
/// reasons join, one `[<dir>] <reason>` section per child in name order.
fn fan_out(
    host: Harness,
    kind: Kind,
    event: &Event,
    stdin: &[u8],
    children: &[PathBuf],
) -> (Verdict, String) {
    let mut verdicts = Vec::new();
    let mut blocks = Vec::new();
    let mut diag = String::new();
    for child in children {
        let paths = flow_paths(event, Some(child));
        if vibe_flow::cursor::read_cursor(&paths).is_ok_and(|cursor| cursor.state == "idle") {
            continue;
        }
        let mut one = event.clone();
        one.cwd.clone_from(child);
        let (verdict, d) = repo_owners(host, kind, &one, &one.owner_payload(stdin), Some(child));
        diag.push_str(&d);
        let name = child
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match verdict {
            Verdict::Context(text) => verdicts.push(Verdict::Context(format!("[{name}]\n{text}"))),
            Verdict::Block(reason) => blocks.push(format!("[{name}] {reason}")),
            Verdict::Pass => {}
        }
    }
    if !blocks.is_empty() {
        return (Verdict::Block(blocks.join("\n")), diag);
    }
    (merge(verdicts), diag)
}

fn execute(host: Harness, kind: Kind, stdin: &[u8]) -> Rendered {
    let Some(event) = parse(host, kind, stdin) else {
        return Rendered::silent();
    };
    let payload = event.owner_payload(stdin);
    let mut notice = None;
    let mut head = String::new();
    let children = event_children(&event);
    if let Some((_, _, note)) = &children {
        head.push_str(note.as_deref().unwrap_or_default());
    }
    let routing = children.as_ref().map(|(all, _, _)| all.as_slice());
    let (verdict, diag) = match kind {
        Kind::PreTool => pre_tool(host, &event, stdin, &payload, routing),
        Kind::PostTool => {
            let (validation, diag) =
                per_file(host, &event, stdin, &payload, routing, post_tool_owners);
            let returned = if host == Harness::Claude {
                flow_context(vibe_flow::hook::delegate_returned(
                    &flow_paths(&event, None),
                    &payload,
                ))
                .verdict
            } else {
                Verdict::Pass
            };
            (merge([validation, returned]), diag)
        }
        Kind::Prompt | Kind::Stop | Kind::SessionStart => {
            if kind == Kind::SessionStart {
                let (line, diag) = reprojection();
                notice = line;
                head.insert_str(0, &diag);
            }
            if kind == Kind::SessionStart && host == Harness::Hermes {
                chain(vec![Box::new(store_instructions)])
            } else if let Some((_, capped, _)) = children {
                fan_out(host, kind, &event, stdin, &capped)
            } else {
                repo_owners(host, kind, &event, &payload, None)
            }
        }
    };
    // A stop that already blocked once must not block again, or the turn never ends.
    let verdict = match verdict {
        Verdict::Block(_) if kind == Kind::Stop && event.stop_active => Verdict::Pass,
        other => other,
    };
    let mut out = render_full(host, kind, &verdict, notice.as_deref());
    if out.code != 2 {
        out.stderr.extend_from_slice(head.as_bytes());
        out.stderr.extend_from_slice(diag.as_bytes());
    }
    out
}

/// Runs one hook event for `host` over its stdin, with the streams. Fails open: anything the
/// engine cannot read or finish is exit 0 with no output.
pub fn run_full(host: Harness, kind: Kind, stdin: &[u8]) -> Rendered {
    catch_unwind(AssertUnwindSafe(|| execute(host, kind, stdin)))
        .unwrap_or_else(|_| Rendered::silent())
}

/// [`run_full`]'s exit code and stdout.
pub fn run(host: Harness, kind: Kind, stdin: &[u8]) -> (u8, Vec<u8>) {
    let out = run_full(host, kind, stdin);
    (out.code, out.stdout)
}
