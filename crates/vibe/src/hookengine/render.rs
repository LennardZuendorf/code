//! The per-host output of a verdict.
use serde_json::{Value, json};

use super::event::Kind;
use crate::paths::Harness;

/// What the engine decided for one event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing to say.
    Pass,
    /// Text for the model.
    Context(String),
    /// A proven block, with the reason the model is shown.
    Block(String),
}

/// A rendered result: the process exit code and both streams.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rendered {
    /// The process exit code.
    pub code: u8,
    /// Bytes for stdout.
    pub stdout: Vec<u8>,
    /// Bytes for stderr.
    pub stderr: Vec<u8>,
}

impl Rendered {
    /// Exit 0, no output.
    pub fn silent() -> Rendered {
        Rendered {
            code: 0,
            stdout: Vec::new(),
            stderr: Vec::new(),
        }
    }
}

fn line(value: &Value) -> Vec<u8> {
    let mut out = value.to_string().into_bytes();
    out.push(b'\n');
    out
}

fn claude_context(kind: Kind, text: &str) -> Value {
    match kind {
        // Stop has no model-context channel; the text reaches the user instead.
        Kind::Stop => json!({ "systemMessage": text }),
        _ => json!({"hookSpecificOutput": {
            "hookEventName": kind.claude_name(),
            "additionalContext": text,
        }}),
    }
}

/// Renders `verdict` for `host`. `notice` is a one-line message for the user, shown by the
/// hosts that have a channel for it.
pub fn render_full(host: Harness, kind: Kind, verdict: &Verdict, notice: Option<&str>) -> Rendered {
    match host {
        // Hermes reads a different answer per event (agent/shell_hooks.py `_RESPONSE_PARSERS`):
        // `pre_tool_call` blocks on `decision: block` or on exit 2; `pre_verify` treats
        // `decision: block` as "keep going"; `pre_llm_call` takes `context`, and the same block
        // there would veto the user's whole turn, so it is never rendered. `post_tool_call`
        // output is ignored by Hermes.
        Harness::Hermes => match (kind, verdict) {
            (Kind::PreTool, Verdict::Block(reason)) => Rendered {
                code: 2,
                stdout: line(&json!({"decision": "block", "reason": reason})),
                stderr: format!("{reason}\n").into_bytes(),
            },
            (Kind::Stop, Verdict::Block(reason)) => Rendered {
                code: 0,
                stdout: line(&json!({"decision": "block", "reason": reason})),
                stderr: Vec::new(),
            },
            (Kind::Prompt | Kind::SessionStart, Verdict::Context(text)) => Rendered {
                code: 0,
                stdout: line(&json!({ "context": text })),
                stderr: Vec::new(),
            },
            _ => Rendered::silent(),
        },
        Harness::Claude | Harness::Codex | Harness::Droid | Harness::Opencode | Harness::Omp => {
            match verdict {
                Verdict::Block(reason) => Rendered {
                    code: 2,
                    stdout: line(&json!({"decision": "block", "reason": reason})),
                    stderr: format!("{reason}\n").into_bytes(),
                },
                Verdict::Context(text) => {
                    let mut doc = claude_context(kind, text);
                    if let (Some(note), Some(map)) = (notice, doc.as_object_mut()) {
                        map.insert("systemMessage".into(), Value::String(note.to_string()));
                    }
                    Rendered {
                        code: 0,
                        stdout: line(&doc),
                        stderr: Vec::new(),
                    }
                }
                Verdict::Pass => match notice {
                    Some(note) => Rendered {
                        code: 0,
                        stdout: line(&json!({ "systemMessage": note })),
                        stderr: Vec::new(),
                    },
                    None => Rendered::silent(),
                },
            }
        }
    }
}

/// Renders `verdict` for `host`: the exit code and stdout.
pub fn render(host: Harness, kind: Kind, verdict: &Verdict) -> (u8, Vec<u8>) {
    let out = render_full(host, kind, verdict, None);
    (out.code, out.stdout)
}
