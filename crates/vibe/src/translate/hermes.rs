//! Hermes: `mcp_servers` entries of `config.yaml`, rendered as YAML text.
//!
//! Every value is a JSON string, array or object: JSON is valid YAML, so quoting and escaping
//! need no YAML emitter of their own. Hermes expands `${VAR}` in every string of a server
//! (`tools/mcp_tool_config.py` `_interpolate_env_vars`), so placeholders stay.
use vibe_core::json::{self, Value};

use super::{Translated, require_target};
use crate::store::mcp::{McpServer, Transport};

/// One server: its name and its `key: value` lines (values already rendered).
#[derive(Clone, Debug, PartialEq)]
pub struct HermesServer {
    /// The key under `mcp_servers`.
    pub name: String,
    /// The fields in order; each value is one line of YAML.
    pub fields: Vec<(&'static str, String)>,
}

/// A JSON string, which is also a YAML double-quoted scalar.
pub fn quoted(s: &str) -> String {
    json::to_compact(&Value::str(s))
}

fn list(items: &[String]) -> String {
    let items: Vec<String> = items.iter().map(|i| quoted(i)).collect();
    format!("[{}]", items.join(", "))
}

fn map(pairs: &[(String, String)]) -> String {
    let items: Vec<String> = pairs
        .iter()
        .map(|(k, v)| format!("{}: {}", quoted(k), quoted(v)))
        .collect();
    format!("{{{}}}", items.join(", "))
}

/// A mapping key as YAML: bare when it is a plain word, else quoted. YAML 1.1 (what Hermes
/// reads the file with) turns bare `off`, `no`, `yes`, `on`, `true`, `null` and friends into
/// booleans or null, so those are quoted too.
pub fn key(name: &str) -> String {
    let plain = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let reserved = matches!(
        name.to_ascii_lowercase().as_str(),
        "y" | "n" | "yes" | "no" | "true" | "false" | "on" | "off" | "null"
    );
    if plain && !reserved {
        name.to_string()
    } else {
        quoted(name)
    }
}

/// Translates one server. A disabled server stays, as `enabled: false`; Hermes picks stdio or
/// HTTP from `command` or `url`, so no `type` key is written.
pub fn hermes(s: &McpServer) -> Translated<HermesServer> {
    if let Some(skip) = require_target(s) {
        return skip;
    }
    let mut fields: Vec<(&'static str, String)> = Vec::new();
    match s.transport {
        Transport::Stdio => {
            fields.push(("command", quoted(s.command.as_deref().unwrap_or_default())));
            if !s.args.is_empty() {
                fields.push(("args", list(&s.args)));
            }
            if !s.env.is_empty() {
                fields.push(("env", map(&s.env)));
            }
        }
        Transport::Http => {
            fields.push(("url", quoted(s.url.as_deref().unwrap_or_default())));
            if !s.headers.is_empty() {
                fields.push(("headers", map(&s.headers)));
            }
        }
    }
    if !s.enabled {
        fields.push(("enabled", "false".to_string()));
    }
    Translated::Ok(HermesServer {
        name: s.name.clone(),
        fields,
    })
}
