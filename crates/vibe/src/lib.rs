//! `vibe`: the v0.5 CLI front door over the global store.
pub mod adapters;
pub mod cmd;
pub mod exec;
pub mod flow;
pub mod hookengine;
pub mod hooks_json;
pub mod legacy;
pub mod links;
pub mod localstate;
pub mod paths;
pub mod payload;
pub mod plan;
pub mod repoinit;
pub mod state;
pub mod store;
pub mod tooling;
pub mod translate;
pub mod ui;
pub mod workspace;

use std::ffi::OsStr;
use std::path::Path;

/// The identity probe this binary answers under any of its names (`vibe`, `vibe-flow`,
/// `vibe-spec`). A binary of the same name that cannot answer it is not ours.
pub const MULTICALL_PROBE: &str = "--vibe-multicall";

/// The first word the identity probe prints, followed by this build's version.
pub const MULTICALL_MARKER: &str = "vibe-multicall";

/// A tool a copy or symlink of `vibe` can stand in for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Spec,
    Flow,
}

/// The tool the program name selects: `vibe-spec` and `vibe-flow`, with or without a directory or `.exe`.
pub fn multicall(argv0: &OsStr) -> Option<Tool> {
    match Path::new(argv0).file_stem()?.to_str()? {
        "vibe-spec" => Some(Tool::Spec),
        "vibe-flow" => Some(Tool::Flow),
        _ => None,
    }
}
