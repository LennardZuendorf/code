//! The standing-rule channels the prompt and session-start hooks render.
//!
//! A deliberately small subset of the Node engine's content layer
//! (`engine/content.mjs`), enough for what a global install has at runtime:
//!
//! - the shipped defaults, embedded: the `user-prompt` standing rule
//!   (`style.ste100`), an empty `user-prompt.event` and an empty `session-start`;
//! - a root `vibe.json`: per channel `blocks` (replace), `add`, `remove` and
//!   `enabled`; per block an inline `summary` (or `body`), `enabled`; and
//!   `placeholders`;
//! - `{{state}}`-style placeholders, resolved from the cursor and the machine.
//!
//! Not ported: `.vibe/blocks/**.md` and `blocks.<id>.file` (file-backed blocks),
//! `sources` and `{{lessons:…}}`, `body` rendering, budgets and lints, and
//! project overrides of the flow's own `user-prompt.level` / `user-prompt.edge`
//! channels (those two are composed in code, see [`crate::inject`]).
//!
//! Never fails: an absent, unreadable or malformed `vibe.json` contributes
//! nothing, so the defaults still render. A channel that renders nothing is
//! silence, never an error.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::machine::Machine;
use crate::paths::FlowPaths;

/// The standing per-turn rule: the shipped `style.ste100` block's summary.
const STYLE_STE100: &str = "style: brief technical English · answer first · one idea per sentence · active voice · cut filler and hedging · keep code, paths, commands byte-exact";

/// A project's `vibe.json` is read up to this many bytes.
const CONFIG_CAP: u64 = 1024 * 1024;

#[derive(Debug, Clone, Default)]
struct Channel {
    blocks: Vec<String>,
    enabled: bool,
    trigger: Trigger,
}

/// Injection cadence of a channel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Trigger {
    /// Every turn (the default for a channel declaring none).
    #[default]
    Level,
    /// Only on the turn after the cursor moved.
    Edge,
    /// Only on a turn that carried an event.
    Event,
}

#[derive(Debug, Clone)]
struct Block {
    summary: String,
    enabled: bool,
}

/// The merged channels, blocks and placeholders for one project.
#[derive(Debug, Clone, Default)]
pub struct Content {
    channels: BTreeMap<String, Channel>,
    blocks: BTreeMap<String, Block>,
    placeholders: BTreeMap<String, String>,
}

/// The live cursor and machine the placeholders resolve against.
pub struct Resolver<'a> {
    /// The cursor's state key.
    pub state: &'a str,
    /// The cursor's feature, empty when there is none.
    pub feature: &'a str,
    /// The state machine, when it loaded.
    pub machine: Option<&'a Machine>,
}

impl Content {
    /// The shipped defaults merged under the project's `vibe.json`.
    pub fn load(paths: &FlowPaths) -> Content {
        let mut content = Content::defaults();
        if let Some(config) = read_config(paths) {
            content.merge(&config);
        }
        content
    }

    fn defaults() -> Content {
        let mut content = Content::default();
        content.blocks.insert(
            "style.ste100".to_string(),
            Block {
                summary: STYLE_STE100.to_string(),
                enabled: true,
            },
        );
        for (name, blocks) in [
            ("user-prompt", vec!["style.ste100"]),
            ("user-prompt.event", vec![]),
            ("session-start", vec![]),
        ] {
            let trigger = if name == "user-prompt.event" {
                Trigger::Event
            } else {
                Trigger::Level
            };
            content.channels.insert(
                name.to_string(),
                Channel {
                    blocks: blocks.into_iter().map(str::to_string).collect(),
                    enabled: true,
                    trigger,
                },
            );
        }
        content
    }

    fn merge(&mut self, config: &Value) {
        if let Some(blocks) = config.get("blocks").and_then(Value::as_object) {
            for (id, entry) in blocks {
                let Some(entry) = entry.as_object() else {
                    continue;
                };
                let base = self.blocks.get(id).cloned().unwrap_or(Block {
                    summary: String::new(),
                    enabled: true,
                });
                let text = |key: &str| {
                    entry
                        .get(key)
                        .and_then(Value::as_str)
                        .map(|text| text.trim().to_string())
                };
                let summary = text("summary")
                    .or_else(|| (!base.summary.is_empty()).then_some(base.summary.clone()))
                    .or_else(|| text("body"))
                    .unwrap_or_default();
                let enabled = entry
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(base.enabled);
                self.blocks.insert(id.clone(), Block { summary, enabled });
            }
        }
        if let Some(placeholders) = config.get("placeholders").and_then(Value::as_object) {
            for (name, value) in placeholders {
                if let Some(text) = value.as_str() {
                    self.placeholders.insert(name.clone(), text.to_string());
                }
            }
        }
        if let Some(channels) = config.get("channels").and_then(Value::as_object) {
            for (name, entry) in channels {
                let Some(entry) = entry.as_object() else {
                    continue;
                };
                let channel = self.channels.entry(name.clone()).or_insert(Channel {
                    blocks: Vec::new(),
                    enabled: true,
                    trigger: Trigger::Level,
                });
                if let Some(ids) = string_list(entry.get("blocks")) {
                    channel.blocks = ids;
                }
                for id in string_list(entry.get("add")).unwrap_or_default() {
                    if !channel.blocks.contains(&id) {
                        channel.blocks.push(id);
                    }
                }
                if let Some(gone) = string_list(entry.get("remove")) {
                    channel.blocks.retain(|id| !gone.contains(id));
                }
                if entry.get("enabled").and_then(Value::as_bool) == Some(false) {
                    channel.enabled = false;
                }
                match entry.get("trigger").and_then(Value::as_str) {
                    Some("level") => channel.trigger = Trigger::Level,
                    Some("edge") => channel.trigger = Trigger::Edge,
                    Some("event") => channel.trigger = Trigger::Event,
                    _ => {}
                }
            }
        }
    }

    /// The per-turn channels beyond the flow's own level and edge, in emission
    /// order: the event channel first, then every other `user-prompt.*` channel
    /// and the standing `user-prompt` channel by name. Each carries its cadence.
    pub fn prompt_channels(&self) -> Vec<(String, Trigger)> {
        let mut names: Vec<&String> = self
            .channels
            .keys()
            .filter(|name| {
                (name.as_str() == "user-prompt" || name.starts_with("user-prompt."))
                    && !matches!(name.as_str(), "user-prompt.level" | "user-prompt.edge")
            })
            .collect();
        names.sort_by(|a, b| {
            let lead = |name: &str| u8::from(name != "user-prompt.event");
            lead(a).cmp(&lead(b)).then_with(|| a.cmp(b))
        });
        names
            .into_iter()
            .filter_map(|name| {
                let channel = self.channels.get(name)?;
                channel.enabled.then(|| (name.clone(), channel.trigger))
            })
            .collect()
    }

    /// One channel's text: its enabled blocks' summaries, one per line, with a
    /// trailing newline; empty when the channel is absent, disabled or blank.
    pub fn render(&self, name: &str, resolver: &Resolver<'_>) -> String {
        let Some(channel) = self.channels.get(name).filter(|channel| channel.enabled) else {
            return String::new();
        };
        let lines: Vec<String> = channel
            .blocks
            .iter()
            .filter_map(|id| self.blocks.get(id))
            .filter(|block| block.enabled && !block.summary.trim().is_empty())
            .map(|block| self.interpolate(block.summary.trim(), resolver))
            .collect();
        if lines.is_empty() {
            return String::new();
        }
        format!("{}\n", lines.join("\n"))
    }

    fn interpolate(&self, text: &str, resolver: &Resolver<'_>) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find("{{") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let name = after.find("}}").map(|end| &after[..end]);
            match name.filter(|name| is_placeholder(name)) {
                Some(name) => {
                    match self.resolve(name, resolver) {
                        Some(value) => out.push_str(&value),
                        None => {
                            out.push_str("{{");
                            out.push_str(name);
                            out.push_str("}}");
                        }
                    }
                    rest = &after[name.len() + 2..];
                }
                None => {
                    out.push_str("{{");
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        out
    }

    /// Built-ins win over config placeholders, so a project cannot freeze `state`.
    fn resolve(&self, name: &str, resolver: &Resolver<'_>) -> Option<String> {
        let entry = || resolver.machine.and_then(|m| m.state_of(resolver.state));
        let list = |key: &str| -> String {
            match entry().and_then(|state| state.get(key)) {
                Some(Value::Array(items)) => items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
                Some(Value::String(text)) => text.clone(),
                _ => String::new(),
            }
        };
        match name {
            "state" => Some(resolver.state.to_string()),
            "flow" => Some(resolver.state.split('.').next().unwrap_or("").to_string()),
            "phase" => Some(match resolver.state.split_once('.') {
                Some((_, phase)) => phase.to_string(),
                None => resolver.state.to_string(),
            }),
            "feature" => Some(if resolver.feature.is_empty() {
                "<feature>".to_string()
            } else {
                resolver.feature.to_string()
            }),
            "next" => Some(list("next")),
            "transition" => Some(transition(resolver.state, resolver.machine)),
            "writes" => Some(list("writes")),
            "reads" => Some(list("reads")),
            "delegates" => Some(list("delegates")),
            "exit" => Some(
                entry()
                    .and_then(|state| state.get("exit"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            ),
            other => self.placeholders.get(other).cloned(),
        }
    }
}

/// The commands that cross the state's legal edges, `|`-joined in machine order.
/// A gated edge needs a human, so it renders as its `/flow … confirm` form; every
/// other edge is the writer, `vibe flow state set <to>`.
pub fn transition(state: &str, machine: Option<&Machine>) -> String {
    let Some(machine) = machine else {
        return String::new();
    };
    machine
        .next(state)
        .into_iter()
        .filter(|to| !to.is_empty())
        .map(|to| {
            if machine.gate(state, &to) {
                format!("/flow {to} confirm")
            } else {
                format!("vibe flow state set {to}")
            }
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

fn is_placeholder(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
}

fn string_list(value: Option<&Value>) -> Option<Vec<String>> {
    value.and_then(Value::as_array).map(|items| {
        items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    })
}

/// Reads `<root>/vibe.json` as a regular file only (no link followed, size
/// capped); anything else is "no config".
fn read_config(paths: &FlowPaths) -> Option<Value> {
    use std::io::Read;
    let path = paths.root().join("vibe.json");
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.len() > CONFIG_CAP {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&path)
        .ok()?
        .take(CONFIG_CAP)
        .read_to_end(&mut bytes)
        .ok()?;
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(Value::is_object)
}
