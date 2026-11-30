//! The one hard refusal of `remove` and `archive` (design §5.7): a workspace that is mid-flow.
use std::io::Write;

use vibe_core::dirs::Env;
use vibe_core::exit;
use vibe_flow::cursor;
use vibe_flow::paths::FlowPaths;

use super::registry::Entry;
use crate::flow::FlowEnv;

/// Refuses when the workspace root, or any repository worktree, is not idle.
///
/// Every cursor is read through the flow tool's own reader, rooted at the folder that owns
/// it. An unreadable cursor refuses too: it cannot be treated as idle. The error is one line,
/// ready for `vibe: <msg>`; it names the root whose cursor is live, so the way out it offers
/// works.
pub fn mid_flow(env: &Env, entry: &Entry) -> Result<(), String> {
    let roots =
        std::iter::once(entry.root.as_path()).chain(entry.repos.iter().map(|r| r.path.as_path()));
    for root in roots {
        let paths = FlowPaths::resolve(Some(root), None, root, &FlowEnv(env));
        match cursor::read_cursor(&paths) {
            Ok(c) if c.flow == "idle" => {}
            Ok(c) => {
                return Err(format!(
                    "refused: {} is mid-flow ({}) — finish with compound or run: vibe flow --root {} state set idle",
                    entry.id,
                    c.state,
                    root.display()
                ));
            }
            Err(e) => {
                return Err(format!(
                    "refused: {} has an unreadable flow cursor and cannot be treated as idle: {e}",
                    entry.id
                ));
            }
        }
    }
    Ok(())
}

/// Prints a failure as one `vibe: <msg>` line and maps the result to an exit code.
pub(super) fn finish(result: Result<(), String>, err: &mut dyn Write) -> u8 {
    match result {
        Ok(()) => exit::OK,
        Err(msg) => {
            let _ = writeln!(err, "vibe: {}", super::start::one_line(&msg));
            exit::FINDINGS
        }
    }
}
