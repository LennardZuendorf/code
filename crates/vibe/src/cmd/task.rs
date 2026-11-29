//! `vibe task`: task workspace commands over explicit cwd and environment.
use std::fs;
use std::io::Write;
use std::path::PathBuf;

use vibe_core::dirs::Env;
use vibe_core::exit;

use crate::paths::Paths;
use crate::workspace::start::{self, StartRequest};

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
    /// A verb a later task implements.
    NotYet,
}

/// Runs a task verb; returns the exit code.
pub fn task(command: TaskCommand, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match command {
        TaskCommand::Start(args) => start(args, out, err),
        TaskCommand::NotYet => {
            let _ = writeln!(err, "vibe: not yet implemented");
            exit::USAGE
        }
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
