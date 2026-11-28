//! The normalized hook event and the per-host payload parsers.
use std::path::PathBuf;

use serde_json::{Map, Value};

use crate::paths::Harness;

/// What happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A session began.
    SessionStart,
    /// The user submitted a prompt.
    Prompt,
    /// A tool is about to run.
    PreTool,
    /// A tool ran.
    PostTool,
    /// The agent finished its turn.
    Stop,
}

impl Kind {
    /// Every kind, in the order the CLI lists them.
    pub const ALL: [Kind; 5] = [
        Kind::SessionStart,
        Kind::Prompt,
        Kind::PreTool,
        Kind::PostTool,
        Kind::Stop,
    ];

    /// The kind's name on the command line.
    pub fn id(self) -> &'static str {
        match self {
            Kind::SessionStart => "session-start",
            Kind::Prompt => "prompt",
            Kind::PreTool => "pre-tool",
            Kind::PostTool => "post-tool",
            Kind::Stop => "stop",
        }
    }

    /// Parses a command-line name; `None` for anything else.
    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.id() == s)
    }

    /// The event name the Claude-shaped owners (`vibe-flow`, `vibe-spec`) expect.
    pub(crate) fn claude_name(self) -> &'static str {
        match self {
            Kind::SessionStart => "SessionStart",
            Kind::Prompt => "UserPromptSubmit",
            Kind::PreTool => "PreToolUse",
            Kind::PostTool => "PostToolUse",
            Kind::Stop => "Stop",
        }
    }

    /// The event names a host's payload may carry for this kind, lowercase.
    fn host_names(self, host: Harness) -> &'static [&'static str] {
        match host {
            // The OpenCode and OMP shims speak Claude's vocabulary back to the binary (the shim
            // contract is documented in payload/{opencode,omp}/vibe.ts).
            Harness::Claude
            | Harness::Codex
            | Harness::Droid
            | Harness::Opencode
            | Harness::Omp => match self {
                Kind::SessionStart => &["sessionstart"],
                Kind::Prompt => &["userpromptsubmit"],
                Kind::PreTool => &["pretooluse"],
                Kind::PostTool => &["posttooluse"],
                Kind::Stop => &["stop"],
            },
            // Verified against hermes 0.23.4 (`hermes hooks test`, agent/shell_hooks.py): only the
            // events whose return value Hermes reads are wired. `on_session_start`,
            // `on_session_end` and `post_llm_call` are observers; session start rides the first
            // `pre_llm_call` (`extra.is_first_turn`), and Stop is `pre_verify`.
            Harness::Hermes => match self {
                Kind::SessionStart | Kind::Prompt => &["pre_llm_call"],
                Kind::PreTool => &["pre_tool_call"],
                Kind::PostTool => &["post_tool_call"],
                Kind::Stop => &["pre_verify"],
            },
        }
    }
}

/// One hook invocation, independent of the host that raised it.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// What happened.
    pub kind: Kind,
    /// The agent's working directory.
    pub cwd: PathBuf,
    /// The tool, in Claude's vocabulary (`Bash`, `Edit`, `Write`, ...), when the event has one.
    pub tool: Option<String>,
    /// The tool's arguments; file tools carry the target as `file_path`.
    pub tool_input: Value,
    /// The submitted prompt text.
    pub prompt: Option<String>,
    /// A Stop that already blocked once in this turn.
    pub stop_active: bool,
    /// The first turn of a Hermes session (`extra.is_first_turn`); always false elsewhere.
    pub first_turn: bool,
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Claude's tool name for a host's spelling; unknown names pass through unchanged.
///
/// Verified spellings: OpenCode 2.4.1 `shell`, `edit`, `write` (and a model-dependent
/// `apply_patch`, unverified); OMP 19.2.1 `bash`, `edit`, `write` (its `edit` is a patch tool
/// in the `hashline`, `apply_patch`, `patch` and `sloppy` modes).
fn canonical_tool(host: Harness, name: &str) -> String {
    // Droid names its shell and file-creation tools `Execute` and `Create` (its own spelling,
    // which hook input always reports); every other Droid tool already has Claude's name.
    if host == Harness::Droid {
        return match name {
            "Execute" => "Bash",
            "Create" => "Write",
            other => other,
        }
        .to_string();
    }
    if matches!(host, Harness::Claude | Harness::Codex) {
        return name.to_string();
    }
    let canon = match name.to_ascii_lowercase().as_str() {
        "bash" | "shell" | "terminal" | "exec" | "run_shell_command" => "Bash",
        "edit"
        | "patch"
        | "apply_patch"
        | "applypatch"
        | "str_replace"
        | "str_replace_editor"
        | "str_replace_based_edit_tool" => "Edit",
        "multiedit" | "multi_edit" => "MultiEdit",
        "write" | "write_file" | "create_file" => "Write",
        "notebookedit" | "notebook_edit" => "NotebookEdit",
        _ => return name.to_string(),
    };
    canon.to_string()
}

/// The tool arguments with the file target spelled `file_path`, as the owners read it: a
/// `path`/`filePath` (OpenCode V2 and OMP file tools), OMP's derived `paths`, or the first file a
/// patch's own headers name. The shims send one event per file of a multi-file patch.
fn canonical_input(host: Harness, input: Value) -> Value {
    if matches!(host, Harness::Claude | Harness::Codex | Harness::Droid) {
        return input;
    }
    let Value::Object(mut map) = input else {
        return input;
    };
    if !map.contains_key("file_path") {
        let alias = ["filePath", "path", "file"]
            .into_iter()
            .find_map(|k| map.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()))
            .map(str::to_string)
            .or_else(|| first_listed_path(&map))
            .or_else(|| first_patched_path(&map));
        if let Some(path) = alias {
            map.insert("file_path".to_string(), Value::String(path));
        }
    }
    Value::Object(map)
}

/// OMP's `edit` input carries a derived `paths` list for policy inspection.
fn first_listed_path(map: &Map<String, Value>) -> Option<String> {
    map.get("paths")?
        .as_array()?
        .iter()
        .find_map(|p| p.as_str().filter(|s| !s.is_empty()))
        .map(str::to_string)
}

/// The text fields a patch tool carries its patch in: OpenCode `patchText`, OMP `input`.
const PATCH_FIELDS: [&str; 4] = ["patchText", "input", "patch", "diff"];

/// The file a patch edits, read from its own headers: Codex-style `*** Add|Update|Delete File:`,
/// OMP's `*** Edit File:` and hashline `[PATH#TAG]` sections. Only the first file is exposed
/// (the event carries one target); the shims send one event per file when they see several.
fn first_patched_path(map: &Map<String, Value>) -> Option<String> {
    PATCH_FIELDS
        .iter()
        .filter_map(|k| map.get(*k).and_then(Value::as_str))
        .find_map(|text| patched_paths(text).into_iter().next())
}

/// Every file named by the headers of a patch, in order: `Add|Update|Delete|Edit File`, the
/// rename destination of `*** Move to:`, both sides of Hermes' `*** Move File: a -> b`, and
/// OMP hashline `[PATH#TAG]` sections. A line quoted inside a hunk starts with `+`, `-` or a
/// space and is never a header.
pub(crate) fn patched_paths(text: &str) -> Vec<String> {
    const PREFIXES: [&str; 4] = [
        "*** Add File:",
        "*** Update File:",
        "*** Delete File:",
        "*** Edit File:",
    ];
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        let mut found: Vec<String> = Vec::new();
        if let Some(rest) = PREFIXES.iter().find_map(|p| line.strip_prefix(p)) {
            found.push(rest.trim().trim_end_matches(" all").to_string());
        } else if let Some(rest) = line.strip_prefix("*** Move to:") {
            found.push(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("*** Move File:") {
            match rest.split_once("->") {
                Some((from, to)) => {
                    found.push(from.trim().to_string());
                    found.push(to.trim().to_string());
                }
                None => found.push(rest.trim().to_string()),
            }
        } else if let Some(path) = line
            .strip_prefix('[')
            .and_then(|l| l.strip_suffix(']'))
            .and_then(|inner| inner.rsplit_once('#'))
            .filter(|(_, tag)| tag.len() == 4 && tag.chars().all(|c| c.is_ascii_hexdigit()))
            .map(|(path, _)| path.to_string())
        {
            found.push(path);
        }
        out.extend(found.into_iter().filter(|p| !p.is_empty()));
    }
    out
}

/// The fields a Codex `apply_patch` / Droid `ApplyPatch` call may carry its patch in. The real
/// field name is unverified until a live Codex probe (smoke `pre-tool-patch`): the guard reads
/// all three and fails open on any other shape.
const HOST_PATCH_FIELDS: [&str; 3] = ["command", "input", "patch"];

/// Whether `tool` is the apply-patch tool of a host whose patch text rides in
/// [`HOST_PATCH_FIELDS`] (Codex `apply_patch`, Droid `ApplyPatch`).
fn is_host_patch_tool(host: Harness, tool: Option<&str>) -> bool {
    matches!(host, Harness::Codex | Harness::Droid)
        && tool.is_some_and(|t| {
            t.eq_ignore_ascii_case("apply_patch") || t.eq_ignore_ascii_case("applypatch")
        })
}

/// Every file the patch text of `event` names, in order, then the event's own `file_path` when
/// it is not among them. Hermes, OpenCode and OMP carry a patch in any of [`PATCH_FIELDS`];
/// Codex and Droid only for their apply-patch tool, from [`HOST_PATCH_FIELDS`]. A shell
/// command is never parsed as a patch.
pub(crate) fn event_patch_files(host: Harness, event: &Event) -> Vec<String> {
    let mut files = if matches!(host, Harness::Hermes | Harness::Opencode | Harness::Omp) {
        all_patched_paths(&event.tool_input, &PATCH_FIELDS)
    } else if is_host_patch_tool(host, event.tool.as_deref()) {
        all_patched_paths(&event.tool_input, &HOST_PATCH_FIELDS)
    } else {
        Vec::new()
    };
    if files.is_empty() {
        return files;
    }
    if let Some(own) = text(&event.tool_input, "file_path")
        && !files.contains(&own)
    {
        files.push(own);
    }
    files
}

/// The tool name the Claude-shaped owners judge a patch call under.
pub(crate) fn owner_tool(host: Harness, tool: Option<&str>) -> Option<String> {
    if is_host_patch_tool(host, tool) {
        Some("Edit".to_string())
    } else {
        tool.map(str::to_string)
    }
}

/// Every file the patch text of `input` names, in order (a V4A patch can touch several).
fn all_patched_paths(input: &Value, fields: &[&str]) -> Vec<String> {
    let Some(map) = input.as_object() else {
        return Vec::new();
    };
    fields
        .iter()
        .filter_map(|k| map.get(*k).and_then(Value::as_str))
        .map(patched_paths)
        .find(|paths| !paths.is_empty())
        .unwrap_or_default()
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "true",
        _ => false,
    }
}

/// Parses `stdin` as `host`'s payload for `kind`.
///
/// `None` when the bytes are empty, not JSON, not an object, or name another event or
/// another host's vocabulary: the caller must then do nothing at all.
pub fn parse(host: Harness, kind: Kind, stdin: &[u8]) -> Option<Event> {
    let payload: Value = serde_json::from_slice(stdin).ok()?;
    if !payload.is_object() {
        return None;
    }
    if let Some(name) = payload.get("hook_event_name") {
        let name = name.as_str()?.to_ascii_lowercase();
        if !kind.host_names(host).contains(&name.as_str()) {
            return None;
        }
    }
    let cwd = match text(&payload, "cwd") {
        Some(cwd) => PathBuf::from(cwd),
        None => std::env::current_dir().ok()?,
    };
    let tool = text(&payload, "tool_name")
        .or_else(|| text(&payload, "tool"))
        .map(|name| canonical_tool(host, &name));
    let input = ["tool_input", "args", "input"]
        .into_iter()
        .find_map(|k| payload.get(k).filter(|v| v.is_object()))
        .cloned()
        .unwrap_or(Value::Null);
    let extra = payload.get("extra");
    // Hermes sends session start as the first `pre_llm_call` of a session, never again.
    let first_turn = host == Harness::Hermes && truthy(extra.and_then(|e| e.get("is_first_turn")));
    if host == Harness::Hermes && kind == Kind::SessionStart && !first_turn {
        return None;
    }
    let prompt = text(&payload, "prompt")
        .or_else(|| text(&payload, "user_message"))
        .or_else(|| extra.and_then(|e| text(e, "user_message")));
    // `pre_verify` re-fires after each nudge with `extra.attempt` counting them: any attempt
    // after the first is Claude's `stop_hook_active`.
    let nudged = host == Harness::Hermes
        && extra
            .and_then(|e| e.get("attempt"))
            .and_then(Value::as_u64)
            .is_some_and(|n| n >= 1);
    Some(Event {
        kind,
        cwd,
        tool,
        tool_input: canonical_input(host, input),
        prompt,
        stop_active: nudged || truthy(payload.get("stop_hook_active")),
        first_turn,
    })
}

impl Event {
    /// The payload the Claude-shaped owners read: the host's own JSON (so `transcript_path`,
    /// `agent_id` and the like survive) with the normalized fields laid over it.
    pub(crate) fn owner_payload(&self, raw: &[u8]) -> Vec<u8> {
        let mut map: Map<String, Value> = match serde_json::from_slice(raw) {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        };
        map.insert(
            "hook_event_name".into(),
            Value::String(self.kind.claude_name().into()),
        );
        map.insert(
            "cwd".into(),
            Value::String(self.cwd.to_string_lossy().into_owned()),
        );
        if let Some(tool) = &self.tool {
            map.insert("tool_name".into(), Value::String(tool.clone()));
        }
        if !self.tool_input.is_null() {
            map.insert("tool_input".into(), self.tool_input.clone());
        }
        if let Some(prompt) = &self.prompt {
            map.insert("prompt".into(), Value::String(prompt.clone()));
        }
        map.insert("stop_hook_active".into(), Value::Bool(self.stop_active));
        Value::Object(map).to_string().into_bytes()
    }
}
