//! `vibe task`: task workspace commands over explicit cwd and environment.
use std::fs;
use std::io::Write;
use std::path::PathBuf;

use vibe_core::dirs::Env;
use vibe_core::exit;

use crate::paths::Paths;
use crate::workspace::start::{self, StartRequest};
use crate::workspace::status;
use crate::workspace::{archive, remove};

/// The arguments of `vibe task start`.
pub struct StartArgs {
    /// The workspace id.
    pub id: String,
    /// Repository selectors.
    pub repos: Vec<String>,
    /// The base ref.
    pub from: Option<String>,
    /// The branch name.
    pub branch: Option<String>,
    /// The brief text.
    pub brief: Option<String>,
    /// A file holding the brief.
    pub brief_file: Option<PathBuf>,
}

/// One `vibe task` verb.
pub enum TaskCommand {
    /// Create or extend a workspace.
    Start(StartArgs),
    /// Show every workspace, one row each.
    List {
        /// Print JSON.
        json: bool,
    },
    /// Show one workspace (or all) with per-repository detail.
    Status {
        /// The workspace id; every workspace when absent.
        id: Option<String>,
        /// Print JSON.
        json: bool,
    },
    /// Remove a workspace.
    Remove {
        /// The workspace id.
        id: String,
    },
    /// Rescue uncommitted spec files, then remove a workspace.
    Archive {
        /// The workspace id.
        id: String,
    },
}

/// Runs a task verb; returns the exit code.
pub fn task(command: TaskCommand, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match command {
        TaskCommand::Start(args) => start(args, out, err),
        TaskCommand::List { json } => report(None, json, false, out, err),
        TaskCommand::Status { id, json } => report(id.as_deref(), json, true, out, err),
        TaskCommand::Remove { id } => lifecycle(&id, false, out, err),
        TaskCommand::Archive { id } => lifecycle(&id, true, out, err),
    }
}

fn start(args: StartArgs, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let brief = match (args.brief, args.brief_file) {
        (Some(_), Some(_)) => {
            let _ = writeln!(err, "vibe: --brief and --brief-file cannot be combined");
            return exit::USAGE;
        }
        (text, None) => text,
        (None, Some(file)) => match fs::read_to_string(&file) {
            Ok(text) => Some(text),
            Err(e) => {
                let _ = writeln!(err, "vibe: {}: {e}", file.display());
                return exit::FINDINGS;
            }
        },
    };
    let env = Env::from_process();
    let paths = match Paths::from_env(&env) {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "vibe: {e}");
            return exit::FINDINGS;
        }
    };
    let cwd = match std::env::current_dir() {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "vibe: cannot read the working directory: {e}");
            return exit::FINDINGS;
        }
    };
    let req = StartRequest {
        id: args.id,
        repos: args.repos,
        from: args.from,
        branch: args.branch,
        brief,
    };
    start::run(&env, &paths, &cwd, req, out, err)
}

/// `vibe task list` and `vibe task status`: print the rows; exit 1 when any row has a problem.
fn report(
    id: Option<&str>,
    json: bool,
    detail: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let env = Env::from_process();
    let rows = Paths::from_env(&env)
        .map_err(|e| e.to_string())
        .and_then(|paths| status::collect(&env, &paths, id));
    let rows = match rows {
        Ok(rows) => rows,
        Err(e) => {
            let _ = writeln!(err, "vibe: {e}");
            return exit::FINDINGS;
        }
    };
    let text = if json {
        status::render_json(&rows)
    } else {
        status::render_table(&rows, detail)
    };
    let _ = out.write_all(text.as_bytes());
    if status::has_problems(&rows) {
        exit::FINDINGS
    } else {
        exit::OK
    }
}

/// `vibe task remove` and `vibe task archive`: both need the store and nothing else.
fn lifecycle(id: &str, archiving: bool, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let env = Env::from_process();
    let paths = match Paths::from_env(&env) {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "vibe: {e}");
            return exit::FINDINGS;
        }
    };
    if archiving {
        archive::run(&env, &paths, id, out, err)
    } else {
        remove::run(&env, &paths, id, out, err)
    }
}
