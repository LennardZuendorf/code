//! OMP: `mcpServers` entries of `~/.omp/agent/mcp.json`.
use vibe_core::json::Value;

use super::{Translated, passthrough, require_target};
use crate::store::mcp::McpServer;

/// Translates one server. OMP expands `${VAR}` in `command`, `args`, `env`, `url` and
/// `headers` when it discovers the file, so placeholders stay; a disabled server is kept
/// with `enabled: false`.
pub fn omp(s: &McpServer) -> Translated<Value> {
    if let Some(skip) = require_target(s) {
        return skip;
    }
    let mut o = passthrough(s);
    if !s.enabled {
        o.insert("enabled", Value::Bool(false));
    }
    Translated::Ok(Value::Object(o))
}
