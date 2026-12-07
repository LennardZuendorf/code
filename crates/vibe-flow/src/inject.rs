//! The flow's two context hooks: the per-turn prompt inject and the session-start
//! doctrine. Ports `runInjectHook` and `runDoctrineHook` of the Node engine
//! (`engine/commands/hook.mjs`) and the `detect-context.sh infer` drift nudge.
//!
//! Both never block (exit 0 always) and both are silent in a repo without flow
//! (no state machine and no cursor), so a global install is a no-op there.
//!
//! The prompt payload is classed by cadence, because the transcript is
//! append-only and every line is re-read on every later turn:
//!
//! - level: every turn, one byte-stable line naming the cursor and its commands;
//! - edge: the full orders (plus the spec pointer and the state's delegates),
//!   once, on the turn after the cursor moved;
//! - event: text worth nothing on a quiet turn — the drift nudge and the warnings
//!   relay the guard and Stop hooks queue, plus any project `user-prompt.event`
//!   channel.
//!
//! Emission order: drift, level, edge, event channel, standing rules, warnings.
//!
//! Edge detection is the one-line marker `.vibe/run/last-inject` holding
//! `<state> <feature>`. Fail-open by design, the inverse of the guard's
//! fail-closed: an absent, unreadable or corrupt marker reads as "moved", which
//! costs one extra edge payload and never loses one. It is written only after
//! the payload composed, so a failure leaves the next turn to re-emit. A non-resume
//! session start deletes it, so a fresh, cleared or compacted session gets the orders.

use std::path::{Path, PathBuf};

use serde_json::Value;
use vibe_core::fs::write_atomic;

use crate::blocks::strip_trailing_newlines;
use crate::cmd::Outcome;
use crate::content::{self, Content, Resolver, Trigger};
use crate::cursor::read_cursor;
use crate::machine::Machine;
use crate::paths::FlowPaths;

/// The `UserPromptSubmit` event name, as the engine spells it.
pub const PROMPT: &str = "user-prompt-submit-inject";
/// The `SessionStart` event name, as the engine spells it.
pub const SESSION_START: &str = "session-start-doctrine";

/// One turn's relay output is capped here, plus a `+N more` trailer.
const RELAY_MAX_LINES: usize = 10;

/// The only line a resumed session gets. Claude replays a SessionStart hook's
/// saved output on `--resume`, so the doctrine and rules are already in context;
/// they may be stale, and the live cursor is the per-turn level line.
pub const RESUME_LINE: &str = "vibe flow: session resumed — the doctrine and rules replayed from the session start may be stale; the per-turn `state=` line is the live cursor.";

fn line(text: &str) -> String {
    format!("{text}\n")
}

fn silent() -> Outcome {
    Outcome::new(0, String::new(), String::new())
}

/// A repo has flow when it carries the state machine or a cursor. Anything else
/// is a repo the global install must leave alone.
fn has_flow(paths: &FlowPaths) -> bool {
    paths.repo_has_flow()
}

/// The cursor's state and feature label (empty when none). A corrupt cursor is
/// idle, exactly as `orders` degrades.
fn cursor_label(paths: &FlowPaths) -> (String, String) {
    match read_cursor(paths) {
        Ok(cursor) => {
            let feature = match &cursor.feature {
                Value::Null | Value::Bool(false) => String::new(),
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            (cursor.state, feature)
        }
        Err(_) => ("idle".to_string(), String::new()),
    }
}

// ---------------------------------------------------------------------------
// prompt
// ---------------------------------------------------------------------------

/// `UserPromptSubmit`: the turn's context. Silent without flow; never blocks.
/// The payload is not read — the turn's prompt text takes no part in it.
pub fn prompt(paths: &FlowPaths, _stdin: &[u8]) -> Outcome {
    if !has_flow(paths) {
        return silent();
    }
    let (state, feature) = cursor_label(paths);
    let machine = Machine::load_paths(paths).ok();
    let resolver = Resolver {
        state: &state,
        feature: &feature,
        machine: machine.as_ref(),
    };
    let content = Content::load(paths);

    let drift = drift(paths, &state, machine.as_ref());
    // Drained here, emitted last: whether this turn carried an event decides
    // which channels are due, and the relay is half of that answer.
    let warns = drain_relay(paths);
    let event_due = drift.is_some() || !warns.is_empty();

    let key = edge_key(&state, &feature);
    let moved = cursor_moved(paths, &key);

    let mut out = String::new();
    if let Some(text) = &drift {
        out.push_str(&line(&format!("vibe-drift: {text}")));
    }
    out.push_str(&line(&format!(
        "state={state} · transition: {}",
        content::transition(&state, machine.as_ref())
    )));
    if moved {
        out.push_str(&edge_text(paths, &state, &feature, machine.as_ref()));
    }
    for (name, trigger) in content.prompt_channels() {
        let due = match trigger {
            Trigger::Level => true,
            Trigger::Edge => moved,
            Trigger::Event => event_due,
        };
        if due {
            out.push_str(&content.render(&name, &resolver));
        }
    }
    out.push_str(&warns);
    record_marker(paths, &key);
    Outcome::new(0, out, String::new())
}

/// The full orders for the state the cursor just moved into: the resolved orders,
/// the state's delegates, then the spec pointer and the lessons tagged for it.
fn edge_text(paths: &FlowPaths, state: &str, feature: &str, machine: Option<&Machine>) -> String {
    let feature_value = if feature.is_empty() {
        Value::Null
    } else {
        Value::String(feature.to_string())
    };
    let mut lines = vec![
        strip_trailing_newlines(&crate::orders::orders_text(paths, state, &feature_value))
            .to_string(),
    ];
    let delegates = machine
        .and_then(|m| m.state_of(state))
        .and_then(|entry| entry.get("delegates"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    if !delegates.is_empty() {
        lines.push(format!("delegates: {delegates}"));
    }
    // Rust composes the edge itself, not the JS edge channel. Read the shared
    // summary and use the same orders/model-tier dispatch classification.
    if state != "quick.fix"
        && crate::status::tier_of(&lines[0]) != "none"
        && let Ok(bytes) = paths.read_data("content/blocks/flow/conduct.md")
        && let Ok(text) = String::from_utf8(bytes)
        && let Some(summary) = crate::blocks::extract(&text, "vibe:summary")
        && !summary.trim().is_empty()
    {
        lines.push(summary.trim().to_string());
    }
    lines.extend(crate::orders::enrichment(paths.root(), state));
    line(&lines.join("\n"))
}

// ---------------------------------------------------------------------------
// edge detection
// ---------------------------------------------------------------------------

fn marker_path(paths: &FlowPaths) -> PathBuf {
    paths.root().join(".vibe").join("run").join("last-inject")
}

/// The one producer of the canonical key, used by writer and reader alike: a
/// feature-less cursor's key has a trailing space, so both sides trim.
fn edge_key(state: &str, feature: &str) -> String {
    format!("{state} {feature}").trim().to_string()
}

fn cursor_moved(paths: &FlowPaths, key: &str) -> bool {
    let Ok(bytes) = std::fs::read(marker_path(paths)) else {
        return true;
    };
    let text = String::from_utf8_lossy(&bytes);
    let stored = text.split('\n').next().unwrap_or("").trim();
    stored.is_empty() || stored != key
}

/// True when `path` (under `root`) or any directory between the two is a symlink. The hook
/// never writes or removes a marker through one: that would leave files outside the project.
fn crosses_link(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return true;
    };
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        cur.push(comp.as_os_str());
        if std::fs::symlink_metadata(&cur).is_ok_and(|m| m.file_type().is_symlink()) {
            return true;
        }
    }
    false
}

/// Best-effort: a marker that cannot be written costs one extra edge payload.
/// Never writes through a link, never fails the hook.
fn record_marker(paths: &FlowPaths, key: &str) {
    let marker = marker_path(paths);
    if crosses_link(paths.root(), &marker) {
        return;
    }
    let Some(dir) = marker.parent() else {
        return;
    };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let _ = write_atomic(&marker, format!("{key}\n").as_bytes());
}

/// Forgets the delivered edge so the next prompt re-emits the orders. Fail-open
/// (a marker that cannot be removed costs one missing edge payload) and never
/// through a link: a linked `.vibe` or a linked marker is left alone.
fn reset_marker(paths: &FlowPaths) {
    let marker = marker_path(paths);
    if crosses_link(paths.root(), &marker) {
        return;
    }
    let _ = std::fs::remove_file(&marker);
}

// ---------------------------------------------------------------------------
// warnings relay
// ---------------------------------------------------------------------------

/// Identical queued lines collapse to one carrying `(xN)`, in first-seen order.
fn collapse(text: &str) -> Vec<String> {
    let mut seen: Vec<(String, usize)> = Vec::new();
    for raw in text.split('\n').filter(|raw| !raw.is_empty()) {
        match seen.iter_mut().find(|(msg, _)| msg == raw) {
            Some((_, count)) => *count += 1,
            None => seen.push((raw.to_string(), 1)),
        }
    }
    seen.into_iter()
        .map(|(msg, count)| {
            if count > 1 {
                format!("{msg} (x{count})")
            } else {
                msg
            }
        })
        .collect()
}

/// Drains and truncates the relay the guard and Stop hooks append to. What the
/// cap drops is dropped for good: the relay is a nudge, not a ledger.
fn drain_relay(paths: &FlowPaths) -> String {
    let Some(log) = paths.relay_log(false) else {
        return String::new();
    };
    let Ok(bytes) = std::fs::read(&log) else {
        return String::new();
    };
    let collapsed = collapse(&String::from_utf8_lossy(&bytes));
    let mut out = String::new();
    for msg in collapsed.iter().take(RELAY_MAX_LINES) {
        out.push_str(&line(&format!("vibe-warn: {msg}")));
    }
    if collapsed.len() > RELAY_MAX_LINES {
        out.push_str(&line(&format!(
            "vibe-warn: +{} more",
            collapsed.len() - RELAY_MAX_LINES
        )));
    }
    if std::fs::write(&log, "").is_err() {
        let _ = std::fs::remove_file(&log);
    }
    out
}

// ---------------------------------------------------------------------------
// drift (the port of `detect-context.sh infer`)
// ---------------------------------------------------------------------------

/// `<advice>` when working-tree activity under `src/` or `tests/` contradicts
/// the cursor, else `None`. Read-only and warn-only: a false positive costs one
/// advisory line. The advice names only the edges the machine allows from the
/// current state (a gated edge in its `/flow … confirm` form), so it can never
/// contradict the level line or steer around a gate; `idle` is always legal.
fn drift(paths: &FlowPaths, state: &str, machine: Option<&Machine>) -> Option<String> {
    // States that legitimately churn src/tests: activity there is not drift.
    if matches!(
        state,
        "feature.impl" | "quick.fix" | "feature.verify" | "quick.verify" | "setup.apply"
    ) {
        return None;
    }
    let rows = crate::hook::porcelain_rows(paths.root())?;
    // `XY path`: the path starts after the 2-column status and a space.
    let touches_code = rows.lines().any(|row| {
        row.get(3..)
            .is_some_and(|path| path.starts_with("src/") || path.starts_with("tests/"))
    });
    if !touches_code {
        return None;
    }
    let legal = content::transition(state, machine);
    let route = if legal.is_empty() {
        "vibe flow state set idle".to_string()
    } else {
        legal
    };
    Some(format!(
        "src/tests edits at {state} — the cursor does not match your work; move it with one of: {route}"
    ))
}

// ---------------------------------------------------------------------------
// session start
// ---------------------------------------------------------------------------

/// `SessionStart`: the doctrine, then the `session-start` channel. A resumed
/// session gets only [`RESUME_LINE`] — its saved output is replayed, so the full
/// text would duplicate it — and keeps the edge marker. Any other source resets it. Timeless text only: nothing cursor-shaped rides this
/// output, because it replays stale. Silent without flow; never blocks.
pub fn session_start(paths: &FlowPaths, stdin: &[u8]) -> Outcome {
    if !has_flow(paths) {
        return silent();
    }
    if source(stdin).as_deref() == Some("resume") {
        return Outcome::new(0, line(RESUME_LINE), String::new());
    }
    // A new, cleared or compacted session has none of the orders the marker says were
    // delivered, so the next prompt must re-emit them. Resume keeps them (replayed).
    reset_marker(paths);
    let mut out = String::new();
    let doctrine = crate::doctrine::doctrine_text(paths);
    if !doctrine.is_empty() {
        out.push_str(&line(&doctrine));
    }
    let content = Content::load(paths);
    // The session channel has no cursor to speak of; state-free placeholders only.
    let resolver = Resolver {
        state: "idle",
        feature: "",
        machine: None,
    };
    out.push_str(&content.render("session-start", &resolver));
    Outcome::new(0, out, String::new())
}

/// The payload's `source` (`startup`, `resume`, `clear`, `compact`), if any.
fn source(stdin: &[u8]) -> Option<String> {
    let doc: Value = serde_json::from_slice(stdin).ok()?;
    doc.get("source")
        .and_then(Value::as_str)
        .map(str::to_string)
}
