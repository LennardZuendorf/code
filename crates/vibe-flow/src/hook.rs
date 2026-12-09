// vibe-spec: literal-file
//! The hook surface: `vibe-flow hook <event>` (F6, plan 1.2).
//!
//! Carries the write-rule path classes verbatim (both roots, exactly as
//! `flow/content/policy.json` spells them) because the guard has to match the
//! data the policy is written in — hence the file-level literal marker.
//!
//! A hook reports through its **exit code**, not through a report: `0` means
//! pass or degrade (the platform cannot tell the two apart), `2` means block
//! and is fed back to the model. Everything this module cannot prove is a
//! block exits `0`, and the one foreign process whose output gets forwarded —
//! the `detect-context.sh decide` fallback — is **shape-gated** first: only a
//! single, reason-bearing `warn:`/`block:` line is forwarded, so a crash, a
//! banner, a partial line or a stray second line can never become a block.
//!
//! Two events, mirroring the frozen oracle pair in
//! `oracles/bash/flow/hooks-fallback/` and the shipped engine
//! (`oracles/js/commands/hook.mjs`):
//!
//! - [`GUARD`] (`PreToolUse`) — file tools get the write policy's verdict
//!   translated to exit codes; a `Bash` call gets the warn-only text sniffer.
//! - [`STOP`] (`Stop`) — the re-entry guard, the warn-only TDD nudge, and the
//!   one promoted tooth: a fresh evidence receipt in a `*.verify` state, and
//!   for a review-bound receipt a matching `passed` run (vibe-review/11).
//!
//! Where the two oracles disagree, this port follows the **engine** (the
//! shipped behaviour) and the difference is pinned as an expected divergence
//! in `tests/parity/flow.json`, never "fixed" by editing the frozen oracle.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::cmd::Outcome;
use crate::cursor::read_cursor;
use crate::paths::FlowPaths;
use crate::policy::{Actor, Verdict, decide_as, load_policy_paths};

/// The `PreToolUse` event name, as the engine spells it.
pub const GUARD: &str = "pre-tool-use-guard";
/// The `Stop` event name, as the engine spells it.
pub const STOP: &str = "stop-gate";

pub use crate::inject::{PROMPT, SESSION_START, prompt, session_start};

/// The gate's escape hatch, byte-identical to the oracle's line.
const ABORT_HINT: &str = "  not verifying? abort with: vibe flow state set idle";

/// The `git status` ceiling (32 MiB, the engine's `PORCELAIN_MAX_BUFFER`):
/// enough for roughly 250k untracked rows, bounded so a runaway status cannot
/// eat the machine. Exceeding it is an *undeterminable* tree, never "clean".
const PORCELAIN_CAP: usize = 32 * 1024 * 1024;

fn line(text: &str) -> String {
    format!("{text}\n")
}

fn pass() -> Outcome {
    Outcome::new(0, String::new(), String::new())
}

/// Reads the hook payload off stdin once. A read failure is an empty payload,
/// not an error: every caller degrades on one.
pub fn read_stdin() -> Vec<u8> {
    let mut buffer = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut buffer);
    buffer
}

/// Runs one event. An absent or unknown name is a silent pass — it is a typo
/// or a `--help`, and the caller must not have read stdin for it.
pub fn run(paths: &FlowPaths, event: &str, stdin: &[u8]) -> Outcome {
    match event {
        GUARD => guard(paths, stdin),
        STOP => stop(paths, stdin),
        PROMPT => prompt(paths, stdin),
        SESSION_START => session_start(paths, stdin),
        _ => pass(),
    }
}

/// Same-turn acceptance context for a completed foreground Claude Agent/Task.
/// The unified hook engine owns host eligibility and renders this plain text.
pub fn delegate_returned(paths: &FlowPaths, stdin: &[u8]) -> Outcome {
    let Ok(payload) = serde_json::from_slice::<Value>(stdin) else {
        return pass();
    };
    if !matches!(
        payload.get("tool_name").and_then(Value::as_str),
        Some("Agent" | "Task")
    ) || payload.get("agent_id").is_some_and(|id| !id.is_null())
        || payload
            .pointer("/tool_response/status")
            .and_then(Value::as_str)
            != Some("completed")
        || payload.pointer("/tool_input/run_in_background") == Some(&Value::Bool(true))
    {
        return pass();
    }
    let Ok(cursor) = read_cursor(paths) else {
        return pass();
    };
    if cursor.state == "idle" {
        return pass();
    }
    let Ok(machine) = crate::machine::Machine::load_paths(paths) else {
        return pass();
    };
    let Some(entry) = machine.state_of(&cursor.state) else {
        return pass();
    };
    let feature = cursor.feature.as_str().filter(|text| {
        !text.is_empty()
            && text.encode_utf16().count() <= 64
            && !text
                .chars()
                .any(|c| c <= '\u{1f}' || matches!(c, '\u{7f}' | '"' | '\\'))
    });
    let writes: Vec<String> = entry
        .get("writes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|path| crate::status::interpolate(path, feature))
        .collect();
    let artifact = if writes.is_empty() {
        "no artifact".to_string()
    } else {
        format!("artifact {}", writes.join(", "))
    };
    Outcome::new(
        0,
        format!(
            "[vibe · delegate returned] {} · {artifact}\naccept met → run the transition · gap → re-dispatch with the finding · 3 gaps in one state → ask the human\n",
            cursor.state
        ),
        String::new(),
    )
}

// ---------------------------------------------------------------------------
// Shared
// ---------------------------------------------------------------------------

/// Appends one line to the warnings relay the inject hook drains next turn.
/// A missing data home (with no embedded data to re-home the log), an unwritable log or a
/// linked relay path (see [`FlowPaths::relay_log`]) is a silent no-op.
fn append_warn(paths: &FlowPaths, message: &str) {
    if !paths.uses_embedded() && !paths.data_dir().is_dir() {
        return;
    }
    let Some(log) = paths.relay_log(true) else {
        return;
    };
    let opened = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log);
    let Ok(mut file) = opened else {
        return;
    };
    let _ = file.write_all(line(message).as_bytes());
}

/// Queues one payload event (F8). Advisory: a refused payload write never
/// changes the hook's verdict, and the pre-flight inside the writer refuses a
/// symlinked leaf rather than following it.
fn append_event(paths: &FlowPaths, message: &str) {
    let _ = crate::payload::append_event(paths, message);
}

// ---------------------------------------------------------------------------
// pre-tool-use-guard
// ---------------------------------------------------------------------------

/// The `PreToolUse` tooth: the write policy for file tools, a warn-only text
/// sniffer for `Bash`.
pub fn guard(paths: &FlowPaths, stdin: &[u8]) -> Outcome {
    let payload: Value = serde_json::from_slice(stdin).unwrap_or(Value::Null);
    let actor = match payload.get("agent_id") {
        None | Some(Value::Null) => Actor::Root,
        Some(_) => Actor::Delegate,
    };
    guard_as(paths, stdin, Some(actor))
}

/// The write guard with verified host identity, or no actor when the host cannot
/// attest it. Actor-blind policy still runs, including every blocking rule.
pub fn guard_as(paths: &FlowPaths, stdin: &[u8], actor: Option<Actor>) -> Outcome {
    match crate::runtime::hook_cursor(paths) {
        Err(err) => {
            return Outcome::new(2, String::new(), format!("vibe-guard: BLOCKED — {err}\n"));
        }
        Ok(Some(cursor)) => {
            let verdict = serde_json::from_slice::<Value>(stdin)
                .map_err(|err| err.to_string())
                .and_then(|payload| crate::runtime::guard(paths, &cursor, &payload));
            return match verdict {
                Ok(()) => pass(),
                Err(err) => {
                    Outcome::new(2, String::new(), format!("vibe-guard: BLOCKED — {err}\n"))
                }
            };
        }
        Ok(None) => {}
    }
    if !paths.flow_enabled() || stdin.is_empty() {
        return pass();
    }
    let payload: Value = serde_json::from_slice(stdin).unwrap_or(Value::Null);
    let tool = payload
        .get("tool_name")
        .and_then(Value::as_str)
        .unwrap_or("");
    if tool == "Bash" {
        let command = payload
            .pointer("/tool_input/command")
            .and_then(Value::as_str)
            .unwrap_or("");
        if command.is_empty() {
            return pass();
        }
        let Some(hit) = sniff_bash(command) else {
            return pass();
        };
        append_warn(
            paths,
            &format!(
                "guard: bash command appears to write {hit} (bypasses the file-tool guard) (warn-only)"
            ),
        );
        append_event(
            paths,
            &format!("guard: bash command appears to write {hit} (warn-only)"),
        );
        return Outcome::new(
            0,
            String::new(),
            line(&format!(
                "vibe-guard: warn — a bash command looks like it writes {hit} (a guarded path); prefer the flow's write surface over a raw shell redirect. (warn-only)"
            )),
        );
    }
    let Some(raw) = target_path(&payload) else {
        return pass();
    };
    let stripped = strip_leading_root(&raw, paths.root());
    let relative = stripped.strip_prefix("./").unwrap_or(&stripped).to_string();
    let verdict = in_process_verdict(paths, &relative, actor)
        .unwrap_or_else(|| spawned_verdict(paths, &relative));
    if let Some(reason) = verdict.strip_prefix("block:") {
        append_event(paths, &format!("guard: blocked {relative} — {reason}"));
        return Outcome::new(
            2,
            String::new(),
            line(&format!("vibe-guard: BLOCKED — {reason}"))
                + &line(
                    "vibe-guard: transition with vibe flow state set, or edit within the current state's write rules.",
                ),
        );
    }
    if let Some(reason) = verdict.strip_prefix("warn:") {
        append_warn(paths, &format!("guard: {reason}"));
        append_event(paths, &format!("guard: {reason}"));
        return Outcome::new(
            0,
            String::new(),
            line(&format!("vibe-guard: warn — {reason}")),
        );
    }
    pass()
}

/// `tool_input.file_path`, else `tool_input.notebook_path`; both must be a
/// non-empty string.
fn target_path(payload: &Value) -> Option<String> {
    let input = payload.get("tool_input")?.as_object()?;
    for key in ["file_path", "notebook_path"] {
        let found = input
            .get(key)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty());
        if let Some(text) = found {
            return Some(text.to_string());
        }
    }
    None
}

/// `p` with a leading `<root>/` removed; `p == root` is left alone so the
/// policy, not this helper, has the last word on an odd spelling.
fn strip_leading_root(path: &str, root: &Path) -> String {
    let root = root.to_string_lossy();
    if path == root {
        return path.to_string();
    }
    let prefix = if root.ends_with('/') {
        root.to_string()
    } else {
        format!("{root}/")
    };
    path.strip_prefix(&prefix).unwrap_or(path).to_string()
}

/// The write-invariant verdict, answered in process. `None` means the policy
/// **data** is unusable (absent, unreadable, refused, or a warn/block with no
/// reason) — the one case that falls back to the script, because answering
/// `allow` from an empty rule set would make every hard block vanish.
fn in_process_verdict(paths: &FlowPaths, relative: &str, actor: Option<Actor>) -> Option<String> {
    let loaded = load_policy_paths(paths);
    if !loaded.errors.is_empty() || loaded.policy.rules.is_empty() {
        return None;
    }
    let state = read_cursor(paths).map_or_else(|_| "idle".to_string(), |cursor| cursor.state);
    let decision = decide_as(&loaded.policy, relative, &state, actor);
    if decision.verdict == Verdict::Allow {
        return Some("allow".to_string());
    }
    if decision.reason.is_empty() {
        return None;
    }
    Some(format!("{}:{}", decision.verdict.as_str(), decision.reason))
}

/// The script fallback, for policy data the engine cannot use. Its stdin is
/// nailed shut: a `decide` that decided to read more input must not wedge the
/// hook, and the hook's own stdin is already spent.
fn spawned_verdict(paths: &FlowPaths, relative: &str) -> String {
    // Embedded data has no script: nothing is spawned, and unusable policy data is an allow.
    if !paths.detect_script().exists() {
        return "allow".to_string();
    }
    let output = Command::new("bash")
        .arg(paths.detect_script())
        .arg("decide")
        .arg(relative)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    let stdout = output.ok().map(|out| out.stdout);
    shape_gated(stdout.as_deref())
}

/// Forward the fallback's answer only when the output **proves** it is one:
/// a single line reading exactly `allow`, or `warn:<reason>` / `block:<reason>`
/// with a non-empty reason. Every other shape — a spawn failure, a banner, a
/// diagnostic, a reasonless verdict, a real verdict followed by a second line
/// — is an allow. A block is a claim about the user's write; it has to be
/// provable from the bytes, not inferred from "the process printed something".
///
/// Only **trailing newlines** are dropped, exactly as the bash fallback's
/// `$(…)` drops them: both verdict shapes are anchored at the first byte
/// (`is_verdict`'s `block:?*`, the fallback's `case "$VERDICT"`), so
/// `"  block:x"` is a diagnostic with a block inside it, not a block.
fn shape_gated(stdout: Option<&[u8]>) -> String {
    let Some(bytes) = stdout else {
        return "allow".to_string();
    };
    let lossy = String::from_utf8_lossy(bytes);
    let text = lossy.trim_end_matches('\n');
    if is_verdict(text) {
        text.to_string()
    } else {
        "allow".to_string()
    }
}

/// The verdict contract `detect-context.sh`'s own `is_verdict` states.
fn is_verdict(text: &str) -> bool {
    if text.contains('\n') {
        return false;
    }
    if text == "allow" {
        return true;
    }
    for prefix in ["warn:", "block:"] {
        if let Some(reason) = text.strip_prefix(prefix) {
            return !reason.is_empty();
        }
    }
    false
}

/// The destructive verbs the sniffer treats as a write: a whitespace-delimited
/// whole word, exactly as the oracle's `(^|\s)(tee|truncate|mv|cp|rm)(\s|$)`.
const WRITE_WORDS: [&str; 5] = ["tee", "truncate", "mv", "cp", "rm"];

const LESSONS: [&str; 2] = ["docs/spec/lessons.md", ".spec/lessons.md"];
const ROOT_SPEC: [&str; 8] = [
    "docs/spec/product.md",
    "docs/spec/tech.md",
    "docs/spec/design.md",
    "docs/spec/plan.md",
    ".spec/product.md",
    ".spec/tech.md",
    ".spec/design.md",
    ".spec/plan.md",
];

/// The warn-only `Bash` sniffer: the guarded path class a write-shaped command
/// appears to touch, or `None`. False positives are certain (it is a text
/// scan), which is exactly why it can only warn.
fn sniff_bash(command: &str) -> Option<String> {
    if !writes(command) {
        return None;
    }
    if let Some(index) = find_guarded(command, &LESSONS) {
        return Some(LESSONS[index].to_string());
    }
    if let Some(index) = find_guarded(command, &ROOT_SPEC) {
        let spelling = if ROOT_SPEC[index].starts_with("docs/") {
            "docs/spec/"
        } else {
            ".spec/"
        };
        return Some(format!(
            "a root {spelling}{{product,tech,design,plan}}.md doc"
        ));
    }
    if hits_state_json(command) {
        if is_sanctioned_writer(command) {
            return None; // sanctioned writer: never warn
        }
        return Some(".agents/skills/vibe/state.json (use vibe flow state set)".to_string());
    }
    None
}

/// The cursor's sanctioned writers: the retired script and its replacement, `vibe flow state set`
/// (also spelled `vibe-flow state set`). A command driving one is never warned about the cursor.
fn is_sanctioned_writer(command: &str) -> bool {
    command.contains("set-state.sh")
        || command.contains("vibe flow state set")
        || command.contains("vibe-flow state set")
}

/// A write-shaped operator anywhere: a redirect, a destructive verb, or an
/// in-place `sed`. Evaluated per line because both oracle legs see one line at
/// a time (`grep -E` here, `.` never matching `\n` in the engine).
fn writes(command: &str) -> bool {
    command.split('\n').any(|line| {
        line.contains('>')
            || line
                .split_ascii_whitespace()
                .any(|word| WRITE_WORDS.contains(&word))
            || sed_in_place(line)
    })
}

/// `(^|\s)sed(\s|$).*-i`: a `sed` word with `-i` anywhere after it on the line.
fn sed_in_place(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < line.len() {
        let start = index;
        while index < line.len() && !bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if &line[start..index] == "sed" && line[index..].contains("-i") {
            return true;
        }
        while index < line.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
    }
    false
}

/// The oracle's `(^|[^A-Za-z0-9_])` guard: the match must not be glued to a
/// word, so `xdocs/spec/lessons.md` is not a hit while `…/docs/spec/…` is.
fn boundary_before(text: &str, index: usize) -> bool {
    match text[..index].chars().next_back() {
        None => true,
        Some(char) => !(char.is_ascii_alphanumeric() || char == '_'),
    }
}

/// The leftmost boundary-anchored occurrence of any needle, as its index.
fn find_guarded(text: &str, needles: &[&str]) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut best: Option<(usize, usize)> = None;
    for (index, needle) in needles.iter().enumerate() {
        let wanted = needle.as_bytes();
        let mut at = 0;
        while at + wanted.len() <= bytes.len() {
            if &bytes[at..at + wanted.len()] == wanted && boundary_before(text, at) {
                if best.is_none_or(|(position, _)| at < position) {
                    best = Some((at, index));
                }
                break;
            }
            at += 1;
        }
    }
    best.map(|(_, index)| index)
}

/// `.agents/skills/vibe/state.json` is matched unanchored by the oracle;
/// `flow/state.json` is boundary-anchored.
fn hits_state_json(command: &str) -> bool {
    command.contains(".agents/skills/vibe/state.json")
        || find_guarded(command, &["flow/state.json"]).is_some()
}

// ---------------------------------------------------------------------------
// stop-gate
// ---------------------------------------------------------------------------

/// The `Stop` gate: re-entry guard, TDD nudge (warn-only), evidence receipt
/// (the one promoted block).
pub fn stop(paths: &FlowPaths, stdin: &[u8]) -> Outcome {
    match crate::runtime::hook_cursor(paths) {
        Err(err) => {
            return Outcome::new(2, String::new(), format!("vibe-gate: BLOCKED — {err}\n"));
        }
        Ok(Some(cursor)) => {
            // A v2 cursor never degrades to the v1 receipt tooth: the trusted
            // collector it would need does not exist, so verify/ship fail closed.
            if matches!(cursor["phase"].as_str(), Some("verify" | "ship"))
                && let Err(err) = crate::evidence::production_readiness(&cursor, None)
            {
                return Outcome::new(2, String::new(), format!("vibe-gate: BLOCKED — {err}\n"));
            }
            return pass();
        }
        Ok(None) => {}
    }
    if stop_hook_active(stdin) {
        return pass();
    }
    if !paths.flow_enabled() {
        return pass();
    }
    let (state, feature) = cursor_state_feature(paths);
    // Only two predicates consult the working tree; an idle Stop must do no
    // git work at all (the hook has a 10 s platform timeout, and a killed
    // Stop hook does not block).
    let tree = if tree_needed(&state) {
        git_porcelain(paths.root())
    } else {
        Tree::unknown()
    };
    let mut stderr = String::new();
    let mut warn = |message: &str| {
        stderr.push_str(&line(&format!("vibe-gate: {message}")));
        append_warn(paths, &format!("gate: {message}"));
        append_event(paths, &format!("gate: {message}"));
    };
    if let Some(message) = predicate_tdd(&state, &tree.text) {
        warn(&message);
    }
    let blocked = evidence_receipt_check(paths, &state, feature.as_deref(), &tree, &mut warn);
    match blocked {
        Some(blocked) => {
            let first = blocked.lines().next().unwrap_or("");
            let detail = first.strip_prefix("vibe-gate: BLOCKED — ").unwrap_or(first);
            append_event(paths, &format!("gate: blocked — {detail}"));
            Outcome::new(2, String::new(), stderr + &blocked)
        }
        None => Outcome::new(0, String::new(), stderr),
    }
}

/// A Stop that already fired must not block again, or the block loops
/// forever. `true` and `"true"` both count — reading a truthy value as
/// "already re-entered" costs one turn of gate enforcement, while reading it
/// as "first entry" wedges the session, so the fail-safe direction is this one.
fn stop_hook_active(stdin: &[u8]) -> bool {
    if stdin.is_empty() {
        return false;
    }
    let Ok(value) = serde_json::from_slice::<Value>(stdin) else {
        return false;
    };
    match value.get("stop_hook_active") {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => text == "true",
        _ => false,
    }
}

/// The cursor's state and feature; any failure is `idle` with no feature.
fn cursor_state_feature(paths: &FlowPaths) -> (String, Option<String>) {
    match read_cursor(paths) {
        Ok(cursor) => {
            let feature = feature_name(&cursor.feature);
            (cursor.state, feature)
        }
        Err(_) => ("idle".to_string(), None),
    }
}

/// The receipt name a persisted cursor feature resolves to.
///
/// Null, false and an empty string remain unnamed. Other scalar values follow
/// the frozen Bash reader with jq; numeric zero therefore names a receipt even
/// though the JS oracle treats it as unnamed. Bash without jq extracts quoted
/// strings only. Containers already differ between the oracles; use compact
/// JSON here. The cursor writer still accepts only strings or null.
fn feature_name(feature: &Value) -> Option<String> {
    match feature {
        Value::Null | Value::Bool(false) => None,
        Value::String(text) if text.is_empty() => None,
        Value::String(text) => Some(text.clone()),
        scalar => Some(scalar.to_string()),
    }
}

fn tree_needed(state: &str) -> bool {
    matches!(
        state,
        "feature.impl" | "quick.fix" | "feature.verify" | "quick.verify"
    )
}

/// What `git` answered. Three cases, and the difference between the last two
/// is load-bearing: "I could not look" is not "nothing changed".
struct Tree {
    /// `git status` answered; `text` is the truth, `""` meaning clean.
    determined: bool,
    /// There is no work tree here at all — the documented existence-only pass.
    no_git: bool,
    /// Decoded project-relative porcelain for the warn-only TDD predicate.
    text: String,
    entries: Vec<(String, String, Option<String>)>,
    /// Why an undetermined answer happened.
    why: String,
}

impl Tree {
    fn unknown() -> Tree {
        Tree {
            determined: false,
            no_git: false,
            text: String::new(),
            entries: Vec::new(),
            why: String::new(),
        }
    }
}

/// What the second `git` call produced: stdout bytes, or the reason it never
/// answered.
enum Status {
    Output(Vec<u8>),
    Failed(String),
}

/// The three-way answer, from what the two calls gave back (pure, so the
/// fail-closed path is testable without spawning anything).
fn tree_from(inside: bool, status: Status) -> Tree {
    if !inside {
        return Tree {
            determined: false,
            no_git: true,
            text: String::new(),
            entries: Vec::new(),
            why: String::new(),
        };
    }
    match status {
        Status::Failed(why) => Tree {
            determined: false,
            no_git: false,
            text: String::new(),
            entries: Vec::new(),
            why,
        },
        Status::Output(bytes) => {
            let mut records = bytes.split(|b| *b == 0).filter(|r| !r.is_empty());
            let mut entries = Vec::new();
            let mut rows = Vec::new();
            while let Some(record) = records.next() {
                if record.len() < 3 {
                    continue;
                }
                let xy = String::from_utf8_lossy(&record[..2]).into_owned();
                let path = String::from_utf8_lossy(&record[3..]).into_owned();
                let origin = if xy.contains(['R', 'C']) {
                    records.next()
                } else {
                    None
                };
                rows.push(match origin {
                    Some(origin) => format!("{xy} {} -> {path}", String::from_utf8_lossy(origin)),
                    None => format!("{xy} {path}"),
                });
                entries.push((
                    xy,
                    path,
                    origin.map(|o| String::from_utf8_lossy(o).into_owned()),
                ));
            }
            Tree {
                determined: true,
                no_git: false,
                text: rows.join("\n"),
                entries,
                why: String::new(),
            }
        }
    }
}

/// The working tree's porcelain rows (`XY path`, one per line), or `None` when
/// there is no answer: not a work tree, or `git` failed. For the drift nudge,
/// which stays silent on anything it cannot prove.
pub(crate) fn porcelain_rows(root: &Path) -> Option<String> {
    let tree = git_porcelain(root);
    tree.determined.then_some(tree.text)
}

/// `git status --porcelain -z -uall -- .` — one row per untracked FILE, which is what
/// makes the staleness scan able to name the file the human touched and to
/// exclude this harness's own markers without excluding the project's files
/// sitting beside them.
fn git_porcelain(root: &Path) -> Tree {
    let check = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--is-inside-work-tree", "--show-prefix"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let check = match check {
        Ok(check) if check.status.success() => check,
        _ => return tree_from(false, Status::Failed(String::new())),
    };
    let check_text = String::from_utf8_lossy(&check.stdout);
    let prefix = check_text
        .split_once('\n')
        .map_or("", |(_, tail)| tail.strip_suffix('\n').unwrap_or(tail));
    let spawned = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain", "-z", "-uall", "--", "."])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(err) => return tree_from(true, Status::Failed(err.kind().to_string())),
    };
    let mut bytes = Vec::new();
    let overflowed = match child.stdout.take() {
        Some(mut out) => read_capped(&mut out, PORCELAIN_CAP, &mut bytes),
        None => true,
    };
    if overflowed {
        let _ = child.kill();
        let _ = child.wait();
        return tree_from(true, Status::Failed("ENOBUFS".to_string()));
    }
    match child.wait() {
        Ok(status) if status.success() => {
            let mut tree = tree_from(true, Status::Output(bytes));
            tree.entries = tree
                .entries
                .into_iter()
                .filter_map(|(xy, path, origin)| {
                    path.strip_prefix(prefix)
                        .filter(|p| !p.is_empty())
                        .map(|p| {
                            (
                                xy,
                                p.to_string(),
                                origin.map(|o| o.strip_prefix(prefix).unwrap_or(&o).to_string()),
                            )
                        })
                })
                .collect();
            tree.text = tree
                .entries
                .iter()
                .map(|(xy, p, origin)| match origin {
                    Some(o) => format!("{xy} {o} -> {p}"),
                    None => format!("{xy} {p}"),
                })
                .collect::<Vec<_>>()
                .join("\n");
            tree
        }
        _ => tree_from(true, Status::Failed("git status failed".to_string())),
    }
}

/// Reads at most `cap` bytes; `true` when the source held more.
fn read_capped(source: &mut impl Read, cap: usize, into: &mut Vec<u8>) -> bool {
    let mut limited = source.take(cap as u64 + 1);
    let _ = limited.read_to_end(into);
    into.len() > cap
}

/// The `/`-joined spelling a gate message shows for `path`.
///
/// The frozen oracle prints `$ROOT/<rel>` and its separator is always `/`, so
/// the gate text is byte-identical across platforms only if `\` never leaks
/// into it. Decided against `oracles/bash/flow/hooks-fallback/stop-gate.sh`:
/// the oracle is the contract, the test is not.
#[cfg(windows)]
fn shown_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(not(windows))]
fn shown_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Keep values inside one diagnostic line; escaping backslash makes it unambiguous.
fn diagnostic_value(value: &str) -> String {
    value
        .chars()
        .map(|ch| match ch {
            '\\' => "\\\\".to_string(),
            ch if ch.is_control() && (ch as u32 <= 0x1f || ch == '\u{7f}') => {
                format!("\\x{:02x}", ch as u32)
            }
            ch => ch.to_string(),
        })
        .collect()
}

/// `(^|/)segment/` — the segment must begin the row or follow a `/`.
fn has_segment(row: &str, segment: &str) -> bool {
    let needle = format!("{segment}/");
    row.starts_with(&needle) || row.contains(&format!("/{needle}"))
}

/// Predicate 1 — impl touched `src/**` but no `tests/**`. Warn-only.
fn predicate_tdd(state: &str, changed: &str) -> Option<String> {
    if state != "feature.impl" && state != "quick.fix" {
        return None;
    }
    if changed.is_empty() {
        return None;
    }
    let rows = changed.split('\n').filter(|row| !row.is_empty());
    let mut touches_src = false;
    let mut touches_tests = false;
    for row in rows {
        touches_src |= has_segment(row, "src");
        touches_tests |= has_segment(row, "test") || has_segment(row, "tests");
    }
    if touches_src && !touches_tests {
        return Some(format!(
            "in {state}, src changed with no test changes — TDD expects a reproducing/covering test. (warn-only)"
        ));
    }
    None
}

/// The paths this harness itself writes on the turns it is gating. `run/` covers the cursor,
/// evidence and the inject marker, so a project's own `.vibe/blocks/**` still counts as a change.
/// The bare marker stays excluded as the pre-layout location, so an install upgraded in place
/// does not wedge the gate on a stale one.
fn own_runtime_state(paths: &FlowPaths, path: &str) -> bool {
    let evidence = paths.posix_relative(&paths.legacy_evidence_dir());
    if path.starts_with(".vibe/run/")
        || path == evidence
        || path.starts_with(&format!("{evidence}/"))
    {
        return true;
    }
    if path == paths.posix_relative(&paths.warnings_log()) {
        return true;
    }
    path == ".vibe/last-inject"
}

/// Predicate 2 — the one promoted blocking tooth. Returns the block text, or
/// `None` to continue.
fn evidence_receipt_check(
    paths: &FlowPaths,
    state: &str,
    feature: Option<&str>,
    tree: &Tree,
    warn: &mut dyn FnMut(&str),
) -> Option<String> {
    if state != "feature.verify" && state != "quick.verify" {
        return None;
    }
    let name = match (state, feature) {
        ("quick.verify", _) => "quick.md".to_string(),
        (_, Some(feature)) => format!("feature-{feature}.md"),
        (_, None) => {
            warn(
                "in feature.verify but the cursor names no feature — cannot resolve the evidence receipt; skipping the gate. (warn-only)",
            );
            return None;
        }
    };
    let current = paths.evidence_dir().join(&name);
    let legacy = paths.legacy_evidence_dir().join(&name);
    // A present new receipt is authoritative, including invalid or stale ones.
    let legacy_layout = (paths.legacy_cursor_path().exists()
        || paths.root().join(".agents/flow/state.json").exists())
        && !paths.cursor_path().exists();
    let receipt = if !matches!(crate::cursor::regular_file_absent(&current), Ok(true))
        || (!legacy.exists() && !legacy_layout)
    {
        current
    } else {
        legacy
    };
    let shown = diagnostic_value(&shown_path(&receipt));
    let existing = std::fs::metadata(&receipt)
        .ok()
        .filter(std::fs::Metadata::is_file);
    let Some(receipt_stat) = existing else {
        return Some(
            line(&format!(
                "vibe-gate: BLOCKED — {state} needs an evidence receipt before 'done'."
            )) + &line(&format!("  expected: {shown}"))
                + &line(
                    "  it must record the commands you ran and their observed output (per unit ID for a feature).",
                )
                + &line(ABORT_HINT),
        );
    };
    if let Some(blocked) = receipt_staleness(paths, &receipt_stat, &shown, tree) {
        return Some(blocked);
    }
    review_binding_check(paths, state, &receipt, &shown, warn)
}

/// Today's rule after existence: the receipt must be newer than every changed
/// path. `None` means the receipt rule passed.
fn receipt_staleness(
    paths: &FlowPaths,
    receipt_stat: &std::fs::Metadata,
    shown: &str,
    tree: &Tree,
) -> Option<String> {
    // Fail CLOSED on an undeterminable tree: the receipt exists, so the only
    // question left is whether the tree moved under it, and "unknown" must not
    // read as "nothing changed". `no_git` is deliberately NOT this case — a
    // target without git has always degraded to existence-only, and blocking
    // it would wedge every such install.
    if !tree.determined {
        if tree.no_git {
            return None;
        }
        return Some(
            line(
                "vibe-gate: BLOCKED — the working tree state could not be determined, so the receipt cannot be trusted.",
            ) + &line(&format!("  receipt: {shown}"))
                + &line(&format!(
                    "  git status --porcelain -z -uall did not answer ({}).",
                    tree.why
                ))
                + &line(
                    "  a huge UN-IGNORED untracked tree is the usual cause — gitignore it (or commit it) and re-run the Stop.",
                )
                + &line(
                    "  \"I could not look\" is not \"nothing changed\", so this blocks rather than passing you through.",
                )
                + &line(ABORT_HINT),
        );
    }
    if tree.text.is_empty() {
        return None;
    }
    let Ok(receipt_time) = receipt_stat.modified() else {
        return None;
    };
    for (status, path, _) in &tree.entries {
        if status.contains('D') {
            continue;
        }
        if own_runtime_state(paths, path) {
            continue;
        }
        let checked = std::fs::metadata(paths.root().join(path)).and_then(|stat| stat.modified());
        let modified = match checked {
            Ok(modified) => modified,
            Err(err) => {
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) && !path.contains('\u{fffd}')
                {
                    continue;
                }
                return Some(
                    line(
                        "vibe-gate: BLOCKED — a changed path could not be checked, so the receipt cannot be trusted.",
                    ) + &line(&format!("  receipt: {shown}"))
                        + &line(&format!(
                            "  could not stat: {} ({})",
                            diagnostic_value(path),
                            diagnostic_value(&err.to_string())
                        ))
                        + &line(
                            "  fix or remove that path, then re-run verification and rewrite the receipt.",
                        )
                        + &line(ABORT_HINT),
                );
            }
        };
        if modified > receipt_time {
            return Some(
                line("vibe-gate: BLOCKED — the evidence receipt is stale.")
                    + &line(&format!("  receipt: {shown}"))
                    + &line(&format!(
                        "  changed after it was written: {}",
                        diagnostic_value(path)
                    ))
                    + &line(
                        "  re-run verification and rewrite the receipt with fresh commands + output.",
                    )
                    + &line(ABORT_HINT),
            );
        }
    }
    None
}

/// The receipt's frontmatter can hold at most this many lines, opening and
/// closing `---` included. The bash twin reads the head with `head -n`.
const FRONTMATTER_MAX_LINES: usize = 32;

const RERUN_HINT: &str = "  re-run the review with: vibe-flow review --record";

/// The frontmatter body of a receipt: line 1 is exactly `---` and a later line
/// among the first [`FRONTMATTER_MAX_LINES`] is exactly `---`. NUL bytes are
/// dropped first, because the bash twin's `read` drops them.
fn frontmatter(bytes: &[u8]) -> Option<Vec<String>> {
    let clean: Vec<u8> = bytes.iter().copied().filter(|b| *b != 0).collect();
    let text = String::from_utf8_lossy(&clean);
    let lines: Vec<&str> = text.split('\n').take(FRONTMATTER_MAX_LINES).collect();
    if lines.first() != Some(&"---") {
        return None;
    }
    let close = lines.iter().skip(1).position(|l| *l == "---")? + 1;
    Some(lines[1..close].iter().map(|l| (*l).to_string()).collect())
}

/// The first `key:` line's value, trimmed of spaces and tabs.
fn front_value<'a>(body: &'a [String], key: &str) -> Option<&'a str> {
    let prefix = format!("{key}:");
    body.iter()
        .find_map(|l| l.strip_prefix(&prefix))
        .map(|v| v.trim_matches([' ', '\t']))
}

fn lower_hex(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `rev-[0-9a-f]{12}-[0-9]+`.
fn review_run_ok(run: &str) -> bool {
    let Some((hex, n)) = run.strip_prefix("rev-").and_then(|r| r.split_once('-')) else {
        return false;
    };
    hex.len() == 12 && lower_hex(hex) && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
}

/// The one-line `verdict.json` record, exactly
/// `{"verdict":"<v>","candidate":"<c>"}` and a newline; anything else is `None`.
fn verdict_record(bytes: &[u8]) -> Option<(String, String)> {
    let body = std::str::from_utf8(bytes.strip_suffix(b"\n")?).ok()?;
    let rest = body.strip_prefix("{\"verdict\":\"")?;
    let (verdict, rest) = rest.split_once("\",\"candidate\":\"")?;
    let candidate = rest.strip_suffix("\"}")?;
    let digest = candidate.strip_prefix("git-object:")?;
    let verdict_ok = matches!(verdict, "passed" | "gaps_found" | "human_needed");
    let digest_ok = (40..=64).contains(&digest.len()) && lower_hex(digest);
    (verdict_ok && digest_ok).then(|| (verdict.to_string(), candidate.to_string()))
}

/// How a receipt value is shown in a mismatch line: printable ASCII only, so
/// the three twins print the same bytes whatever the receipt holds.
fn shown_front(value: Option<&str>) -> String {
    match value {
        None => "(none)".to_string(),
        Some(v) if v.bytes().all(|b| (b' '..=b'~').contains(&b)) => {
            format!("'{}'", diagnostic_value(v))
        }
        Some(_) => "(unprintable)".to_string(),
    }
}

/// Predicate 2, review half (vibe-review/11): runs only after the receipt rule
/// passed. A receipt with no `run:` frontmatter key keeps the receipt rule
/// alone. A bound receipt passes only when `reviews/<run>/verdict.json` exists,
/// has the one-line shape, agrees with the frontmatter on verdict and
/// candidate, and the verdict is `passed`. A store that exists but cannot be
/// read falls back to the receipt rule with a warn: losing one turn of
/// enforcement is recoverable, wedging a session is not.
fn review_binding_check(
    paths: &FlowPaths,
    state: &str,
    receipt: &Path,
    shown: &str,
    warn: &mut dyn FnMut(&str),
) -> Option<String> {
    let bytes = std::fs::read(receipt).ok()?;
    let body = frontmatter(&bytes)?;
    let run = front_value(&body, "run")?;
    let head = |title: &str| {
        line(&format!("vibe-gate: BLOCKED — {title}")) + &line(&format!("  receipt: {shown}"))
    };
    if !review_run_ok(run) {
        return Some(
            head("the evidence receipt names an invalid review run id.")
                + &line("  run: must match rev-<12 hex>-<number>")
                + &line(RERUN_HINT)
                + &line(ABORT_HINT),
        );
    }
    let file = paths.reviews_dir().join(run).join("verdict.json");
    let file_shown = diagnostic_value(&shown_path(&file));
    let unreadable = |warn: &mut dyn FnMut(&str)| {
        warn(&format!(
            "review run {run}: verdict.json could not be read — applying the receipt rule only. (warn-only)"
        ));
        None
    };
    match crate::cursor::regular_file_absent(&file) {
        Ok(true) => {
            return Some(
                head("the evidence receipt is bound to a review run that does not exist.")
                    + &line(&format!("  run: {run}"))
                    + &line(&format!("  missing: {file_shown}"))
                    + &line(RERUN_HINT)
                    + &line(ABORT_HINT),
            );
        }
        Ok(false) => {}
        Err(_) => return unreadable(warn),
    }
    let Ok(record) = std::fs::read(&file) else {
        return unreadable(warn);
    };
    let Some((verdict, candidate)) = verdict_record(&record) else {
        return Some(
            head("the review run's verdict.json is not the one-line record a review writes.")
                + &line(&format!("  run: {run}"))
                + &line(&format!("  verdict file: {file_shown}"))
                + &line(RERUN_HINT)
                + &line(ABORT_HINT),
        );
    };
    let front_verdict = front_value(&body, "verdict");
    let front_candidate = front_value(&body, "candidate");
    if front_verdict != Some(verdict.as_str()) || front_candidate != Some(candidate.as_str()) {
        let mut text = head("the evidence receipt does not match its review run.")
            + &line(&format!("  run: {run}"));
        if front_verdict != Some(verdict.as_str()) {
            text += &line(&format!(
                "  verdict: receipt {} | run '{verdict}'",
                shown_front(front_verdict)
            ));
        }
        if front_candidate != Some(candidate.as_str()) {
            text += &line(&format!(
                "  candidate: receipt {} | run '{candidate}'",
                shown_front(front_candidate)
            ));
        }
        return Some(text + &line(RERUN_HINT) + &line(ABORT_HINT));
    }
    if verdict != "passed" {
        let route = if state == "quick.verify" {
            "quick.fix"
        } else {
            "feature.impl"
        };
        return Some(
            head(&format!("the review verdict is {verdict}, not passed."))
                + &line(&format!("  run: {run}"))
                + &line(&format!(
                    "  route the findings back with set-state.sh {route} and fix them, or re-run the review with: vibe-flow review --record"
                ))
                + &line(ABORT_HINT),
        );
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use crate::paths::Env;
    use std::fs;
    use std::path::PathBuf;

    struct NoEnv;

    impl Env for NoEnv {
        fn get(&self, _key: &str) -> Option<String> {
            None
        }
    }

    fn scratch(name: &str) -> vibe_core::testscratch::Scratch {
        vibe_core::testscratch::scratch("vibe-flow", name)
    }

    /// A root with the legacy data home: the shipped policy and a placeholder
    /// `detect-context.sh` (the guard only stats it; the in-process answer
    /// never spawns).
    fn root_with_policy(name: &str) -> (vibe_core::testscratch::Scratch, FlowPaths) {
        let root = scratch(name);
        let vibe = root.join(".agents").join("skills").join("vibe");
        fs::create_dir_all(vibe.join("content")).expect("content dir");
        fs::create_dir_all(vibe.join("scripts")).expect("scripts dir");
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../flow/content/policy.json"),
            vibe.join("content").join("policy.json"),
        )
        .expect("copy policy");
        fs::write(vibe.join("scripts").join("detect-context.sh"), "").expect("detect stub");
        let paths = FlowPaths::resolve(Some(&root), None, &root, &NoEnv);
        (root, paths)
    }

    fn set_cursor(root: &Path, state: &str, feature: Option<&str>) {
        let vibe = root.join(".agents").join("skills").join("vibe");
        let (flow, phase) = match state.split_once('.') {
            Some((flow, phase)) => (flow, phase),
            None => (state, state),
        };
        let feature = match feature {
            Some(name) => format!("\"{name}\""),
            None => "null".to_string(),
        };
        let body = format!("{{\"flow\":\"{flow}\",\"phase\":\"{phase}\",\"feature\":{feature}}}");
        fs::write(vibe.join("state.json"), body).expect("write cursor");
    }

    fn stamp(path: &Path, seconds: u64) {
        let file = fs::OpenOptions::new().write(true).open(path).expect("open");
        let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
        file.set_times(fs::FileTimes::new().set_modified(time))
            .expect("set mtime");
    }

    fn payload(tool: &str, input: &str) -> Vec<u8> {
        format!("{{\"tool_name\":\"{tool}\",\"tool_input\":{input}}}").into_bytes()
    }

    // -- guard ---------------------------------------------------------------

    #[test]
    fn a_block_is_two_lines_and_exit_two() {
        let (root, paths) = root_with_policy("guard-block");
        set_cursor(&root, "idle", None);
        let out = guard(
            &paths,
            &payload("Write", r#"{"file_path":"docs/spec/lessons.md"}"#),
        );
        assert_eq!(out.code, 2);
        assert_eq!(out.stdout, "");
        assert_eq!(
            out.stderr,
            "vibe-guard: BLOCKED — docs/spec/lessons.md is writable only during feature.compound, setup.apply, strategy.spec, or quick.verify (current: idle)\n\
             vibe-guard: transition with vibe flow state set, or edit within the current state's write rules.\n"
        );
    }

    #[test]
    fn the_cursor_state_decides_so_the_same_edit_is_allowed_while_compounding() {
        let (root, paths) = root_with_policy("guard-state");
        set_cursor(&root, "feature.compound", Some("auth"));
        let out = guard(
            &paths,
            &payload("Write", r#"{"file_path":"./docs/spec/lessons.md"}"#),
        );
        assert_eq!(out.code, 0);
        assert!(out.stderr.is_empty(), "{}", out.stderr);
    }

    #[test]
    fn a_warn_also_queues_a_line_for_the_relay() {
        let (root, paths) = root_with_policy("guard-warn");
        set_cursor(&root, "feature.impl", Some("auth"));
        let out = guard(
            &paths,
            &payload(
                "Write",
                r#"{"file_path":"docs/spec/features/auth/tech.md"}"#,
            ),
        );
        assert_eq!(out.code, 0);
        assert!(
            out.stderr
                .starts_with("vibe-guard: warn — docs/spec/features edits"),
            "{}",
            out.stderr
        );
        let log = fs::read_to_string(paths.warnings_log()).expect("warnings.log");
        assert!(log.starts_with("guard: docs/spec/features edits"), "{log}");
    }

    #[test]
    fn bash_gets_a_sniff_warning_never_a_block() {
        let (root, paths) = root_with_policy("guard-bash");
        set_cursor(&root, "idle", None);
        let out = guard(
            &paths,
            &payload("Bash", r#"{"command":"echo hi >> docs/spec/lessons.md"}"#),
        );
        assert_eq!(out.code, 0);
        assert_eq!(
            out.stderr,
            "vibe-guard: warn — a bash command looks like it writes docs/spec/lessons.md (a guarded path); prefer the flow's write surface over a raw shell redirect. (warn-only)\n"
        );
        let log = fs::read_to_string(paths.warnings_log()).expect("warnings.log");
        assert_eq!(
            log,
            "guard: bash command appears to write docs/spec/lessons.md (bypasses the file-tool guard) (warn-only)\n"
        );
    }

    #[test]
    fn a_read_only_bash_command_does_not_warn() {
        let (root, paths) = root_with_policy("guard-bash-read");
        set_cursor(&root, "idle", None);
        let out = guard(
            &paths,
            &payload(
                "Bash",
                r#"{"command":"grep -n lessons docs/spec/lessons.md"}"#,
            ),
        );
        assert_eq!(out.code, 0);
        assert!(out.stderr.is_empty(), "{}", out.stderr);
    }

    const ACTOR_POLICY: &str = r#"{"version":1,"rules":[{"id":"src-actor","match":["src/*","tests/*"],"arms":[
        {"states":["feature.impl"],"actor":"root","verdict":"warn","reason":"root conducts; dispatch a delegate (current: {state})"},
        {"states":"*","verdict":"allow","reason":""}]}]}"#;

    fn actor_root(name: &str, state: &str) -> (vibe_core::testscratch::Scratch, FlowPaths) {
        let (root, paths) = root_with_policy(name);
        let vibe = root.join(".agents").join("skills").join("vibe");
        fs::write(vibe.join("content").join("policy.json"), ACTOR_POLICY).expect("actor policy");
        set_cursor(&root, state, Some("x"));
        (root, paths)
    }

    fn payload_with(tool: &str, input: &str, extra: &str) -> Vec<u8> {
        let extra = if extra.is_empty() {
            String::new()
        } else {
            format!(",{extra}")
        };
        format!("{{\"tool_name\":\"{tool}\",\"tool_input\":{input}{extra}}}").into_bytes()
    }

    #[test]
    fn task_3_2_a_file_tool_without_agent_id_is_the_root_and_warns_in_impl() {
        let (_root, paths) = actor_root("actor-root", "feature.impl");
        for tool in ["Edit", "Write", "MultiEdit"] {
            let out = guard(&paths, &payload(tool, r#"{"file_path":"src/a.js"}"#));
            assert_eq!(out.code, 0, "{tool}");
            assert_eq!(
                out.stderr,
                "vibe-guard: warn — root conducts; dispatch a delegate (current: feature.impl)\n",
                "{tool}"
            );
        }
        let out = guard(
            &paths,
            &payload("NotebookEdit", r#"{"notebook_path":"tests/n.ipynb"}"#),
        );
        assert!(out.stderr.starts_with("vibe-guard: warn"), "{}", out.stderr);
    }

    #[test]
    fn task_3_2_a_present_agent_id_is_a_delegate_and_gets_no_verdict() {
        let (_root, paths) = actor_root("actor-delegate", "feature.impl");
        for extra in [
            r#""agent_id":"a1","agent_type":"general-purpose""#,
            r#""agent_id":"a1""#,
            r#""agent_id":"""#,
        ] {
            let out = guard(
                &paths,
                &payload_with("Write", r#"{"file_path":"src/a.js"}"#, extra),
            );
            assert_eq!(out.code, 0);
            assert!(out.stderr.is_empty(), "{extra}: {}", out.stderr);
        }
    }

    #[test]
    fn task_3_2_a_null_agent_id_reads_as_root() {
        let (_root, paths) = actor_root("actor-null", "feature.impl");
        let out = guard(
            &paths,
            &payload_with("Write", r#"{"file_path":"src/a.js"}"#, r#""agent_id":null"#),
        );
        assert!(out.stderr.starts_with("vibe-guard: warn"), "{}", out.stderr);
    }

    #[test]
    fn task_3_2_other_states_never_warn_the_root() {
        for state in ["quick.fix", "feature.verify"] {
            let (_root, paths) = actor_root("actor-state", state);
            let out = guard(&paths, &payload("Write", r#"{"file_path":"src/a.js"}"#));
            assert!(out.stderr.is_empty(), "{state}: {}", out.stderr);
        }
    }

    #[test]
    fn task_3_2_path_spellings_of_src_still_reach_the_root_warn() {
        let (root, paths) = actor_root("actor-spelling", "feature.impl");
        let absolute = format!("{}/src/a.js", root.display());
        for file in [
            "./src/a.js",
            absolute.as_str(),
            "src//a.js",
            "src/sub/../a.js",
            "../x/src/a.js",
        ] {
            let out = guard(
                &paths,
                &payload("Write", &format!("{{\"file_path\":\"{file}\"}}")),
            );
            assert!(
                out.stderr.starts_with("vibe-guard: warn"),
                "{file}: {}",
                out.stderr
            );
        }
    }

    #[test]
    fn task_3_2_paths_outside_src_and_tests_are_not_covered() {
        let (_root, paths) = actor_root("actor-outside", "feature.impl");
        for file in ["flow/engine/x.mjs", "crates/x/src.rs", "lib/a.js"] {
            let out = guard(
                &paths,
                &payload("Write", &format!("{{\"file_path\":\"{file}\"}}")),
            );
            assert!(out.stderr.is_empty(), "{file}: {}", out.stderr);
        }
    }

    #[test]
    fn task_3_2_bash_is_actor_blind_and_never_warns_about_src() {
        let (_root, paths) = actor_root("actor-bash", "feature.impl");
        let guarded = r#"{"command":"echo hi >> docs/spec/lessons.md"}"#;
        let root_out = guard(&paths, &payload("Bash", guarded));
        let delegate_out = guard(&paths, &payload_with("Bash", guarded, r#""agent_id":"a1""#));
        assert!(
            root_out
                .stderr
                .contains("a bash command looks like it writes")
        );
        assert_eq!(root_out.stderr, delegate_out.stderr);
        assert_eq!(root_out.code, delegate_out.code);
        for command in [
            "echo x > src/a.js",
            "echo x | tee src/a.js",
            "cp /tmp/x src/a.js",
            "mv /tmp/x src/a.js",
            "sed -i s/a/b/ src/a.js",
            "git apply /tmp/p.diff",
            "git checkout -- src/a.js",
            "node -e 1 > src/a.js",
            "python -c 1 > src/a.js",
            "patch -p0 < /tmp/p.diff",
        ] {
            for extra in ["", r#""agent_id":"a1""#] {
                let input = format!("{{\"command\":\"{command}\"}}");
                let out = guard(&paths, &payload_with("Bash", &input, extra));
                assert!(out.stderr.is_empty(), "{command}: {}", out.stderr);
            }
        }
    }

    #[test]
    fn a_bash_command_driving_set_state_is_never_warned_about_the_cursor() {
        let (root, paths) = root_with_policy("guard-bash-writer");
        set_cursor(&root, "idle", None);
        let out = guard(
            &paths,
            &payload(
                "Bash",
                r#"{"command":"echo x > .agents/skills/vibe/state.json && bash .agents/skills/vibe/scripts/set-state.sh idle"}"#,
            ),
        );
        assert_eq!(out.code, 0);
        assert!(out.stderr.is_empty(), "{}", out.stderr);
    }

    #[test]
    fn a_bash_command_driving_vibe_flow_state_set_is_never_warned_about_the_cursor() {
        let (root, paths) = root_with_policy("guard-bash-vibe-flow");
        set_cursor(&root, "idle", None);
        for command in [
            "echo x > .agents/skills/vibe/state.json && vibe flow state set idle",
            "echo x > .agents/skills/vibe/state.json && vibe-flow state set idle",
        ] {
            let out = guard(
                &paths,
                &payload(
                    "Bash",
                    &serde_json::json!({ "command": command }).to_string(),
                ),
            );
            assert_eq!(out.code, 0);
            assert!(out.stderr.is_empty(), "{command}: {}", out.stderr);
        }
        // A raw write with no writer still warns, naming the replacement.
        let out = guard(
            &paths,
            &payload(
                "Bash",
                r#"{"command":"echo x > .agents/skills/vibe/state.json"}"#,
            ),
        );
        assert_eq!(out.code, 0);
        assert!(out.stderr.contains("vibe-guard: warn"), "{}", out.stderr);
        let warned = std::fs::read_to_string(paths.warnings_log()).unwrap();
        assert!(warned.contains("(use vibe flow state set)"), "{warned}");
        assert!(!warned.contains("set-state.sh"), "{warned}");
    }

    #[test]
    fn a_missing_detect_script_degrades_to_pass() {
        let (root, paths) = root_with_policy("guard-no-detect");
        fs::remove_file(root.join(".agents/skills/vibe/scripts/detect-context.sh")).expect("rm");
        let out = guard(
            &paths,
            &payload("Write", r#"{"file_path":"docs/spec/lessons.md"}"#),
        );
        assert_eq!(out.code, 0);
        assert!(out.stderr.is_empty(), "{}", out.stderr);
    }

    #[test]
    fn an_empty_or_malformed_payload_degrades_to_pass() {
        let (root, paths) = root_with_policy("guard-empty");
        set_cursor(&root, "idle", None);
        for stdin in [&b""[..], b"not json", b"[]", b"{\"tool_name\":7}"] {
            let out = guard(&paths, stdin);
            assert_eq!(out.code, 0, "{stdin:?}");
            assert!(out.stderr.is_empty(), "{stdin:?}");
        }
    }

    #[test]
    fn a_notebook_edit_uses_its_own_path_field() {
        let (root, paths) = root_with_policy("guard-notebook");
        set_cursor(&root, "idle", None);
        let out = guard(
            &paths,
            &payload("NotebookEdit", r#"{"notebook_path":"docs/spec/plan.md"}"#),
        );
        assert_eq!(out.code, 2);
        assert!(
            out.stderr.starts_with("vibe-guard: BLOCKED — "),
            "{}",
            out.stderr
        );
    }

    // -- the block-vs-crash shape gate --------------------------------------

    #[test]
    fn a_verdict_is_one_reason_bearing_line_and_nothing_else() {
        assert!(is_verdict("allow"));
        assert!(is_verdict("warn:some reason"));
        assert!(is_verdict("block:some reason"));
        assert!(!is_verdict("block:"));
        assert!(!is_verdict("warn:"));
        assert!(!is_verdict(""));
        assert!(!is_verdict("allow\n"));
        assert!(!is_verdict(
            "usage: detect-context.sh decide <path> [state]"
        ));
        assert!(!is_verdict("block:real\nusage banner"));
        assert!(!is_verdict("WARN:shout"));
    }

    #[test]
    fn every_non_proof_maps_to_allow_and_only_a_proof_survives() {
        assert_eq!(shape_gated(None), "allow");
        assert_eq!(shape_gated(Some(b"")), "allow");
        assert_eq!(shape_gated(Some(b"boom\n")), "allow");
        assert_eq!(shape_gated(Some(b"block:\n")), "allow");
        assert_eq!(shape_gated(Some(b"block:a\nblock:b\n")), "allow");
        // Leading whitespace is never part of a verdict: both oracle shapes are
        // anchored on the first byte (the bash `case`, `is_verdict`'s
        // `block:?*`), so a banner that merely contains a block line is a
        // diagnostic and must not become a block.
        assert_eq!(shape_gated(Some(b"  block:real reason\n")), "allow");
        assert_eq!(shape_gated(Some(b"\tallow\n")), "allow");
        // Trailing newlines are dropped exactly as `$(…)` drops them; trailing
        // spaces stay, because `block:?*` counts them as part of the reason.
        assert_eq!(
            shape_gated(Some(b"block:real reason \n\n")),
            "block:real reason "
        );
    }

    // -- the bash sniffer ----------------------------------------------------

    #[test]
    fn the_sniffer_names_the_first_guarded_class() {
        assert_eq!(
            sniff_bash("echo x >> docs/spec/lessons.md").as_deref(),
            Some("docs/spec/lessons.md")
        );
        assert_eq!(
            sniff_bash("cp a .spec/lessons.md").as_deref(),
            Some(".spec/lessons.md")
        );
        assert_eq!(
            sniff_bash("sed -i 's/a/b/' docs/spec/tech.md").as_deref(),
            Some("a root docs/spec/{product,tech,design,plan}.md doc")
        );
        assert_eq!(
            sniff_bash("rm .spec/plan.md").as_deref(),
            Some("a root .spec/{product,tech,design,plan}.md doc")
        );
        assert_eq!(
            sniff_bash("echo x > .agents/skills/vibe/state.json").as_deref(),
            Some(".agents/skills/vibe/state.json (use vibe flow state set)")
        );
        assert_eq!(
            sniff_bash("echo x > flow/state.json").as_deref(),
            Some(".agents/skills/vibe/state.json (use vibe flow state set)")
        );
    }

    #[test]
    fn the_sniffer_needs_a_write_op_and_a_boundary() {
        assert_eq!(sniff_bash("cat docs/spec/lessons.md"), None);
        assert_eq!(sniff_bash("grep -n x .spec/plan.md"), None);
        assert_eq!(sniff_bash("echo x > notes.md"), None);
        assert_eq!(sniff_bash("echo x > xdocs/spec/lessons.md"), None);
        // Unanchored on purpose: the oracle's `state\.json` has no boundary
        // guard, so a longer name that contains it still counts.
        assert_eq!(
            sniff_bash("echo x > .agents/skills/vibe/state.jsonx").as_deref(),
            Some(".agents/skills/vibe/state.json (use vibe flow state set)")
        );
        assert_eq!(sniff_bash("sed docs/spec/plan.md"), None);
        assert_eq!(
            sniff_bash("echo x > docs/spec/lessons.md\n&& tee .agents/skills/vibe/state.json")
                .as_deref(),
            Some("docs/spec/lessons.md")
        );
    }

    // -- stop ----------------------------------------------------------------

    #[test]
    fn a_re_entry_is_a_silent_pass() {
        let (root, paths) = root_with_policy("stop-reentry");
        set_cursor(&root, "feature.verify", Some("auth"));
        for stdin in [
            &b"{\"stop_hook_active\":true}"[..],
            b"{\"stop_hook_active\":\"true\"}",
        ] {
            let out = stop(&paths, stdin);
            assert_eq!(out.code, 0, "{stdin:?}");
            assert!(out.stderr.is_empty(), "{stdin:?}");
        }
        assert!(!stop_hook_active(b"{\"stop_hook_active\":1}"));
        assert!(!stop_hook_active(b"{\"stop_hook_active\":false}"));
        assert!(!stop_hook_active(b"{\"stop_hook_active\":\"TRUE\"}"));
        assert!(!stop_hook_active(b""));
        assert!(!stop_hook_active(b"nope"));
    }

    #[test]
    fn an_idle_stop_does_no_work_and_prints_nothing() {
        let (root, paths) = root_with_policy("stop-idle");
        set_cursor(&root, "idle", None);
        let out = stop(&paths, b"{}");
        assert_eq!(out.code, 0);
        assert!(out.stderr.is_empty(), "{}", out.stderr);
        assert!(out.stdout.is_empty());
    }

    #[test]
    fn a_stop_without_detect_degrades_to_pass() {
        let (root, paths) = root_with_policy("stop-no-detect");
        fs::remove_file(root.join(".agents/skills/vibe/scripts/detect-context.sh")).expect("rm");
        let out = stop(&paths, b"{}");
        assert_eq!(out.code, 0);
        assert!(out.stderr.is_empty(), "{}", out.stderr);
    }

    #[test]
    fn a_missing_receipt_blocks_with_the_expected_path() {
        let (root, paths) = root_with_policy("stop-missing");
        set_cursor(&root, "feature.verify", Some("auth"));
        let receipt = paths.legacy_evidence_dir().join("feature-auth.md");
        let blocked = evidence_receipt_check(
            &paths,
            "feature.verify",
            Some("auth"),
            &Tree::unknown(),
            &mut |_| {},
        )
        .expect("block");
        // The oracle prints `$ROOT/<rel>` — `/`-joined on every platform. Spell
        // the expectation independently of the product helper so this stays a
        // check, not a tautology.
        let expected_path = receipt.display().to_string().replace('\\', "/");
        assert_eq!(
            blocked,
            format!(
                "vibe-gate: BLOCKED — feature.verify needs an evidence receipt before 'done'.\n  expected: {expected_path}\n  it must record the commands you ran and their observed output (per unit ID for a feature).\n{ABORT_HINT}\n"
            )
        );
    }

    #[test]
    fn quick_verify_looks_for_its_own_receipt_name() {
        let (_root, paths) = root_with_policy("stop-quick");
        let blocked =
            evidence_receipt_check(&paths, "quick.verify", None, &Tree::unknown(), &mut |_| {})
                .expect("block");
        assert!(
            blocked.contains("quick.verify needs an evidence receipt"),
            "{blocked}"
        );
        assert!(blocked.contains("/evidence/quick.md"), "{blocked}");
    }

    #[test]
    fn a_verify_state_with_no_feature_warns_instead_of_blocking() {
        let (_root, paths) = root_with_policy("stop-nofeature");
        let mut warned = Vec::new();
        let blocked =
            evidence_receipt_check(&paths, "feature.verify", None, &Tree::unknown(), &mut |m| {
                warned.push(m.to_string());
            });
        assert!(blocked.is_none());
        assert_eq!(
            warned,
            [
                "in feature.verify but the cursor names no feature — cannot resolve the evidence receipt; skipping the gate. (warn-only)"
            ]
        );
    }

    #[test]
    fn a_numeric_feature_still_names_a_receipt_and_blocks() {
        let (root, paths) = root_with_policy("stop-numeric-feature");
        fs::write(
            root.join(".agents/skills/vibe/state.json"),
            "{\"flow\":\"feature\",\"phase\":\"verify\",\"feature\":123}",
        )
        .expect("write cursor");
        let (state, feature) = cursor_state_feature(&paths);
        assert_eq!(state, "feature.verify");
        // Bash with jq and JS both stringify this nonzero numeric feature.
        assert_eq!(feature.as_deref(), Some("123"));
        let out = stop(&paths, b"{}");
        assert_eq!(out.code, 2, "{}", out.stderr);
        assert!(
            out.stderr
                .starts_with("vibe-gate: BLOCKED — feature.verify needs an evidence receipt"),
            "{}",
            out.stderr
        );
        assert!(
            out.stderr.contains("/evidence/feature-123.md"),
            "{}",
            out.stderr
        );
    }

    #[test]
    fn false_features_warn_but_false_strings_and_zero_name_receipts() {
        for (feature, expected_code, expected_name) in [
            (serde_json::json!(false), 0, None),
            (serde_json::json!("false"), 2, Some("false")),
            (serde_json::json!(0), 2, Some("0")),
            (serde_json::json!(true), 2, Some("true")),
        ] {
            let (root, paths) = root_with_policy("stop-feature-types");
            let cursor = serde_json::json!({
                "flow": "feature", "phase": "verify", "feature": feature
            });
            fs::write(
                root.join(".agents/skills/vibe/state.json"),
                cursor.to_string(),
            )
            .expect("write cursor");
            let out = stop(&paths, b"{}");
            assert_eq!(out.code, expected_code, "{feature}: {}", out.stderr);
            if let Some(name) = expected_name {
                assert!(
                    out.stderr.contains(&format!("feature-{name}.md")),
                    "{}",
                    out.stderr
                );
            } else {
                assert!(
                    out.stderr.contains("cursor names no feature"),
                    "{}",
                    out.stderr
                );
            }
        }
    }

    #[test]
    fn null_false_and_empty_features_are_unnamable() {
        assert_eq!(feature_name(&Value::Null), None);
        assert_eq!(feature_name(&serde_json::json!(false)), None);
        assert_eq!(
            feature_name(&serde_json::json!("false")),
            Some("false".into())
        );
        assert_eq!(feature_name(&serde_json::json!("")), None);
        assert_eq!(
            feature_name(&serde_json::json!("auth")),
            Some("auth".into())
        );
        assert_eq!(feature_name(&serde_json::json!(123)), Some("123".into()));
        assert_eq!(feature_name(&serde_json::json!(true)), Some("true".into()));
        assert_eq!(
            feature_name(&serde_json::json!(["a"])),
            Some("[\"a\"]".into())
        );
    }

    fn receipt_root(name: &str) -> (vibe_core::testscratch::Scratch, FlowPaths, PathBuf) {
        let (root, paths) = root_with_policy(name);
        let dir = paths.legacy_evidence_dir();
        fs::create_dir_all(&dir).expect("evidence dir");
        let receipt = dir.join("feature-auth.md");
        fs::write(&receipt, "commands and output\n").expect("receipt");
        stamp(&receipt, 1_600_000_000);
        (root, paths, receipt)
    }

    #[test]
    fn a_fresh_receipt_over_a_quiet_tree_passes() {
        let (_root, paths, _) = receipt_root("stop-fresh");
        let tree = tree_from(true, Status::Output(Vec::new()));
        assert!(
            evidence_receipt_check(&paths, "feature.verify", Some("auth"), &tree, &mut |_| {})
                .is_none()
        );
    }

    #[test]
    fn a_file_changed_after_the_receipt_blocks() {
        let (root, paths, _) = receipt_root("stop-stale");
        let changed = root.join("notes.md");
        fs::write(&changed, "later\n").expect("write");
        stamp(&changed, 1_700_000_000);
        let tree = tree_from(true, Status::Output(b"?? notes.md\0".to_vec()));
        let blocked =
            evidence_receipt_check(&paths, "feature.verify", Some("auth"), &tree, &mut |_| {})
                .expect("block");
        assert!(
            blocked.starts_with("vibe-gate: BLOCKED — the evidence receipt is stale."),
            "{blocked}"
        );
        assert!(
            blocked.contains("  changed after it was written: notes.md\n"),
            "{blocked}"
        );
    }

    #[test]
    fn the_receipts_own_directory_and_the_relay_never_stale_it() {
        let (root, paths, _) = receipt_root("stop-own");
        let relay = paths.warnings_log();
        fs::write(&relay, "gate: something\n").expect("relay");
        stamp(&relay, 1_700_000_000);
        let marker = root.join(".vibe").join("last-inject");
        fs::create_dir_all(marker.parent().expect("parent")).expect("vibe dir");
        fs::write(&marker, "x").expect("marker");
        stamp(&marker, 1_700_000_000);
        let tree = tree_from(
            true,
            Status::Output(
                b"?? .agents/skills/vibe/evidence/feature-auth.md\0?? .agents/skills/vibe/warnings.log\0?? .vibe/run/last-inject\0"
                    .to_vec(),
            ),
        );
        assert!(
            evidence_receipt_check(&paths, "feature.verify", Some("auth"), &tree, &mut |_| {})
                .is_none()
        );
    }

    #[test]
    fn a_deleted_path_is_never_stale() {
        let (_root, paths, _) = receipt_root("stop-deleted");
        let tree = tree_from(true, Status::Output(b" D gone.md\0".to_vec()));
        assert!(
            evidence_receipt_check(&paths, "feature.verify", Some("auth"), &tree, &mut |_| {})
                .is_none()
        );
    }

    #[test]
    fn a_rename_is_judged_by_its_destination() {
        let (root, paths, _) = receipt_root("stop-rename");
        let moved = root.join("moved.md");
        fs::write(&moved, "x\n").expect("write");
        stamp(&moved, 1_700_000_000);
        let tree = tree_from(true, Status::Output(b"R  moved.md\0old.md\0".to_vec()));
        let blocked =
            evidence_receipt_check(&paths, "feature.verify", Some("auth"), &tree, &mut |_| {})
                .expect("block");
        assert!(
            blocked.contains("changed after it was written: moved.md"),
            "{blocked}"
        );
    }

    #[test]
    fn an_undeterminable_tree_fails_closed_only_when_a_receipt_exists() {
        let (_root, paths, _) = receipt_root("stop-unknown");
        let tree = tree_from(true, Status::Failed("ENOBUFS".to_string()));
        let blocked =
            evidence_receipt_check(&paths, "feature.verify", Some("auth"), &tree, &mut |_| {})
                .expect("block");
        assert!(
            blocked
                .starts_with("vibe-gate: BLOCKED — the working tree state could not be determined"),
            "{blocked}"
        );
        assert!(
            blocked.contains("git status --porcelain -z -uall did not answer (ENOBUFS)."),
            "{blocked}"
        );
    }

    #[test]
    fn no_git_at_all_keeps_the_existence_only_pass() {
        let (_root, paths, _) = receipt_root("stop-nogit");
        let tree = tree_from(false, Status::Failed(String::new()));
        assert!(tree.no_git);
        assert!(
            evidence_receipt_check(&paths, "feature.verify", Some("auth"), &tree, &mut |_| {})
                .is_none()
        );
    }

    #[test]
    fn the_three_way_tree_answer_keeps_clean_apart_from_unknown() {
        let clean = tree_from(true, Status::Output(b"".to_vec()));
        assert!(clean.determined);
        assert_eq!(clean.text, "");
        let rows = tree_from(true, Status::Output(b"?? a\0?? b\0".to_vec()));
        assert_eq!(rows.text, "?? a\n?? b");
        let broken = tree_from(true, Status::Failed("git status failed".to_string()));
        assert!(!broken.determined && !broken.no_git);
        assert_eq!(broken.why, "git status failed");
    }

    #[test]
    fn a_src_change_without_tests_warns_only_in_impl_states() {
        let changed = "M  packages/web/src/a.rs";
        assert!(predicate_tdd("feature.impl", changed).is_some());
        assert!(predicate_tdd("quick.fix", changed).is_some());
        assert!(predicate_tdd("feature.verify", changed).is_none());
        assert!(predicate_tdd("idle", changed).is_none());
        assert!(predicate_tdd("feature.impl", "").is_none());
        assert!(
            predicate_tdd(
                "feature.impl",
                "M  packages/web/src/a.rs\nM  packages/web/tests/a.rs"
            )
            .is_none()
        );
        assert!(predicate_tdd("feature.impl", "M  web/src/a.rs\nM  web/test/a.rs").is_none());
        assert!(predicate_tdd("feature.impl", "?? docs/spec/tech.md").is_none());
    }

    // -- routing -------------------------------------------------------------

    #[test]
    fn an_unknown_or_absent_event_is_a_silent_pass() {
        let (_root, paths) = root_with_policy("route");
        for name in ["", "nope", "pre-tool-use"] {
            let out = run(&paths, name, b"junk");
            assert_eq!(out.code, 0, "{name}");
            assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{name}");
        }
    }

    // -- vibe-review/11: the review binding's parsers ---------------------

    #[test]
    fn frontmatter_needs_an_exact_open_and_a_close_inside_the_window() {
        let body = frontmatter(b"---\nrun: x\nverdict: y\n---\nrest\n").expect("frontmatter");
        assert_eq!(body, vec!["run: x".to_string(), "verdict: y".to_string()]);
        assert_eq!(frontmatter(b"---\n---\n"), Some(Vec::new()));
        for none in [
            &b""[..],
            b"text\n---\nrun: x\n---\n",
            b" ---\nrun: x\n---\n",
            b"---\r\nrun: x\r\n---\r\n",
            b"---\nrun: x\n",
            b"---",
        ] {
            assert_eq!(frontmatter(none), None, "{none:?}");
        }
        let filler: String = (0..29).map(|i| format!("k{i}: v\n")).collect();
        let inside = format!("---\nrun: x\n{filler}---\n");
        assert!(frontmatter(inside.as_bytes()).is_some(), "close on line 32");
        let outside = format!("---\nrun: x\n{filler}k: v\n---\n");
        assert_eq!(frontmatter(outside.as_bytes()), None, "close on line 33");
        let nul = frontmatter(b"---\nru\0n: x\n---\n").expect("NUL dropped");
        assert_eq!(front_value(&nul, "run"), Some("x"));
    }

    #[test]
    fn a_front_value_is_the_first_key_line_trimmed_of_spaces_and_tabs() {
        let body: Vec<String> = [
            "  run: indented",
            "run:\t a b \t",
            "run: second",
            "runner: no",
        ]
        .iter()
        .map(|l| (*l).to_string())
        .collect();
        assert_eq!(front_value(&body, "run"), Some("a b"));
        assert_eq!(front_value(&body, "candidate"), None);
        assert_eq!(front_value(&["run:".to_string()], "run"), Some(""));
    }

    #[test]
    fn a_run_id_is_rev_twelve_lower_hex_and_a_number() {
        for ok in ["rev-0123456789ab-1", "rev-ffffffffffff-0042"] {
            assert!(review_run_ok(ok), "{ok}");
        }
        for bad in [
            "",
            "rev-0123456789ab-",
            "rev-0123456789ab",
            "rev-0123456789AB-1",
            "rev-0123456789a-1",
            "rev-0123456789abc-1",
            "rev-0123456789ab-1x",
            "rev-0123456789ab-1-2",
            "rev-0123456789ab-+1",
            "../0123456789ab-1",
            "\"rev-0123456789ab-1\"",
        ] {
            assert!(!review_run_ok(bad), "{bad}");
        }
    }

    #[test]
    fn a_verdict_record_is_exactly_one_line_of_the_review_shape() {
        let c40 = format!("git-object:{}", "a".repeat(40));
        let c64 = format!("git-object:{}", "b".repeat(64));
        for (verdict, candidate) in [
            ("passed", &c40),
            ("gaps_found", &c64),
            ("human_needed", &c40),
        ] {
            let line = format!("{{\"verdict\":\"{verdict}\",\"candidate\":\"{candidate}\"}}\n");
            assert_eq!(
                verdict_record(line.as_bytes()),
                Some((verdict.to_string(), candidate.clone()))
            );
        }
        let good = format!("{{\"verdict\":\"passed\",\"candidate\":\"{c40}\"}}\n");
        let bad = [
            good.trim_end().to_string(),
            format!("{good}\n"),
            format!("{good}\0"),
            good.replace("\":\"", "\": \""),
            good.replace("passed", "PASSED"),
            good.replace("passed", "failed"),
            good.replace(&c40, &format!("git-object:{}", "a".repeat(39))),
            good.replace(&c40, &format!("git-object:{}", "a".repeat(65))),
            good.replace(&c40, &format!("git-object:{}", "A".repeat(40))),
            good.replace(&c40, &"a".repeat(40)),
            format!("{{\"candidate\":\"{c40}\",\"verdict\":\"passed\"}}\n"),
            String::new(),
        ];
        for record in bad {
            assert_eq!(verdict_record(record.as_bytes()), None, "{record:?}");
        }
        assert_eq!(
            verdict_record(b"{\"verdict\":\"passed\",\"candidate\":\"\xff\"}\n"),
            None
        );
    }

    #[test]
    fn a_receipt_value_is_shown_only_when_it_is_printable_ascii() {
        assert_eq!(shown_front(None), "(none)");
        assert_eq!(shown_front(Some("passed")), "'passed'");
        assert_eq!(shown_front(Some("a\\b")), "'a\\\\b'");
        assert_eq!(shown_front(Some("pas\u{e9}")), "(unprintable)");
        assert_eq!(shown_front(Some("a\u{7f}")), "(unprintable)");
    }

    #[test]
    fn only_the_four_ported_events_are_registered() {
        assert_eq!(GUARD, "pre-tool-use-guard");
        assert_eq!(STOP, "stop-gate");
        assert_eq!(PROMPT, "user-prompt-submit-inject");
        assert_eq!(SESSION_START, "session-start-doctrine");
    }

    #[test]
    fn strip_leading_root_only_removes_the_root_prefix() {
        let root = Path::new("/sandbox");
        assert_eq!(strip_leading_root("/sandbox/a/b.md", root), "a/b.md");
        assert_eq!(strip_leading_root("/sandbox", root), "/sandbox");
        assert_eq!(
            strip_leading_root("/elsewhere/a.md", root),
            "/elsewhere/a.md"
        );
        assert_eq!(strip_leading_root("a.md", root), "a.md");
    }
    // flow-v2/1.2: the new receipt wins; the old path is absence-only fallback.
    #[test]
    fn new_runtime_receipts_are_authoritative_with_legacy_fallback() {
        let (root, paths, legacy) = receipt_root("new-receipt");
        let tree = tree_from(true, Status::Output(Vec::new()));
        let new = paths.evidence_dir().join("feature-auth.md");
        fs::create_dir_all(new.parent().unwrap()).unwrap();
        fs::rename(&legacy, &new).unwrap();
        assert!(
            evidence_receipt_check(&paths, "feature.verify", Some("auth"), &tree, &mut |_| {})
                .is_none()
        );
        let source = root.join("src/new.rs");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::write(&source, "changed").unwrap();
        stamp(&new, 1_600_000_000);
        stamp(&source, 1_600_000_001);
        fs::write(&legacy, "fresh old receipt").unwrap();
        stamp(&legacy, 1_600_000_002);
        let tree = tree_from(true, Status::Output(b" M src/new.rs\0".to_vec()));
        assert!(
            evidence_receipt_check(&paths, "feature.verify", Some("auth"), &tree, &mut |_| {})
                .unwrap()
                .contains("receipt is stale")
        );
    }
    fn assert_stale_changed_path(name: &str) {
        let (root, paths, _) = receipt_root("nul-path");
        fs::write(root.join(name), "changed").unwrap();
        stamp(&root.join(name), 1_700_000_000);
        let tree = tree_from(true, Status::Output(format!("?? {name}\0").into_bytes()));
        let block =
            evidence_receipt_check(&paths, "feature.verify", Some("auth"), &tree, &mut |_| {})
                .expect("stale path blocks");
        assert!(block.contains("receipt is stale"));
        assert!(
            block.lines().skip(1).all(|l| l.starts_with("  ")),
            "{block}"
        );
    }

    // flow-v2/F6 review: the preferred producer preserves main's NUL protocol.
    #[cfg(unix)]
    #[test]
    fn newline_changed_path_is_scanned() {
        assert_stale_changed_path("changed\nsecond.txt");
    }

    #[test]
    fn nul_paths_and_every_rename_origin_are_scanned() {
        for name in ["changed file.txt", "å.txt"] {
            assert_stale_changed_path(name);
        }
        for xy in ["R ", "RD", " R", "C "] {
            let (root, paths, _) = receipt_root("origin");
            fs::write(root.join("new.txt"), "changed").unwrap();
            stamp(&root.join("new.txt"), 1_700_000_000);
            let data = format!("{xy} dest\0origin\0?? new.txt\0");
            let tree = tree_from(true, Status::Output(data.into_bytes()));
            let block =
                evidence_receipt_check(&paths, "feature.verify", Some("auth"), &tree, &mut |_| {})
                    .expect("record after origin blocks");
            assert!(
                block.contains("changed after it was written: new.txt"),
                "{xy}: {block}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_changed_symlink_loop_fails_closed_but_vanished_paths_pass() {
        let (root, paths, _) = receipt_root("stat-error");
        std::os::unix::fs::symlink("loop", root.join("loop")).unwrap();
        let tree = tree_from(true, Status::Output(b"?? loop\0".to_vec()));
        let block =
            evidence_receipt_check(&paths, "feature.verify", Some("auth"), &tree, &mut |_| {})
                .expect("unknown stat blocks");
        assert!(block.contains("could not stat: loop"), "{block}");
        fs::remove_file(root.join("loop")).unwrap();
        assert!(
            evidence_receipt_check(&paths, "feature.verify", Some("auth"), &tree, &mut |_| {})
                .is_none()
        );
    }
    // flow-v2/F6 final review: metadata-only evidence uses full ancestry.
    #[cfg(unix)]
    #[test]
    fn receipt_absence_requires_valid_searchable_ancestry() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let mut failures = Vec::new();
        for feature in ["auth", "auth/part"] {
            for kind in [
                "denied-parent",
                "dangling-parent",
                "file-parent",
                "loop-parent",
                "missing-parent",
                "missing-leaf",
                "search-only",
                "search-only-missing",
                "metadata-only",
                "directory-leaf",
                "dangling-leaf",
                "loop-leaf",
                "valid",
            ] {
                let (_root, paths) = root_with_policy("receipt-ancestry");
                let name = format!("feature-{feature}.md");
                let legacy = paths.legacy_evidence_dir().join(&name);
                fs::create_dir_all(legacy.parent().unwrap()).unwrap();
                fs::write(&legacy, "legacy").unwrap();
                let current = paths.evidence_dir().join(&name);
                let dir = current.parent().unwrap().to_path_buf();
                fs::create_dir_all(&dir).unwrap();
                fs::write(&current, "current").unwrap();
                match kind {
                    "denied-parent" => {
                        fs::set_permissions(&dir, fs::Permissions::from_mode(0o0)).unwrap()
                    }
                    "search-only" | "search-only-missing" => {
                        if kind == "search-only-missing" {
                            fs::remove_file(&current).unwrap();
                        }
                        fs::set_permissions(&dir, fs::Permissions::from_mode(0o111)).unwrap()
                    }
                    "metadata-only" => {
                        fs::set_permissions(&current, fs::Permissions::from_mode(0o0)).unwrap()
                    }
                    "dangling-parent" | "file-parent" | "loop-parent" | "missing-parent" => {
                        fs::remove_dir_all(&dir).unwrap();
                        match kind {
                            "dangling-parent" => symlink("missing", &dir).unwrap(),
                            "loop-parent" => symlink(dir.file_name().unwrap(), &dir).unwrap(),
                            "file-parent" => fs::write(&dir, "file").unwrap(),
                            _ => (),
                        }
                    }
                    "missing-leaf" | "directory-leaf" | "dangling-leaf" | "loop-leaf" => {
                        fs::remove_file(&current).unwrap();
                        match kind {
                            "directory-leaf" => fs::create_dir(&current).unwrap(),
                            "dangling-leaf" => symlink("missing", &current).unwrap(),
                            "loop-leaf" => symlink(current.file_name().unwrap(), &current).unwrap(),
                            _ => (),
                        }
                    }
                    _ => (),
                }
                let tree = tree_from(false, Status::Failed(String::new()));
                let block = evidence_receipt_check(
                    &paths,
                    "feature.verify",
                    Some(feature),
                    &tree,
                    &mut |_| {},
                );
                if matches!(
                    kind,
                    "denied-parent" | "search-only" | "search-only-missing"
                ) {
                    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
                }
                let expected = matches!(
                    kind,
                    "denied-parent"
                        | "dangling-parent"
                        | "file-parent"
                        | "loop-parent"
                        | "directory-leaf"
                        | "dangling-leaf"
                        | "loop-leaf"
                );
                if block.is_some() != expected {
                    failures.push(format!("{kind}: expected block={expected}; got {block:?}"));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
    #[test]
    fn receipt_names_keep_nested_feature_components_and_reject_basename_decoys() {
        for feature in ["auth", "auth/part"] {
            for placement in ["current", "basename", "legacy"] {
                let (_root, paths) = root_with_policy("receipt-name");
                let name = format!("feature-{feature}.md");
                let current = paths.evidence_dir().join(&name);
                let receipt = match placement {
                    "legacy" => paths.legacy_evidence_dir().join(&name),
                    "basename" => paths.evidence_dir().join(current.file_name().unwrap()),
                    _ => current.clone(),
                };
                fs::create_dir_all(receipt.parent().unwrap()).unwrap();
                fs::write(&receipt, "observed output").unwrap();
                let tree = tree_from(false, Status::Failed(String::new()));
                let block = evidence_receipt_check(
                    &paths,
                    "feature.verify",
                    Some(feature),
                    &tree,
                    &mut |_| {},
                );
                let expected = placement == "basename" && feature.contains('/');
                assert_eq!(
                    block.is_some(),
                    expected,
                    "{feature}/{placement}: {block:?}"
                );
                if expected {
                    assert!(block.unwrap().contains(&shown_path(&current)));
                }
            }
        }
    }
}
