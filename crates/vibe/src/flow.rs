//! `vibe flow`: the embedded flow tool, run in-process over an explicit cwd and env.
use std::ffi::OsString;
use std::path::Path;

use vibe_core::dirs::Env;

/// Adapts the front door's environment to the flow tool's lookups.
pub(crate) struct FlowEnv<'a>(pub(crate) &'a Env);

impl vibe_flow::paths::Env for FlowEnv<'_> {
    fn get(&self, key: &str) -> Option<String> {
        self.0.var(key).map(str::to_owned)
    }
}

/// Runs one flow invocation without touching the process cwd or environment.
/// Returns the exit code and the buffered stdout and stderr.
pub fn run_flow(cwd: &Path, args: &[&str], env: &Env) -> (u8, Vec<u8>, Vec<u8>) {
    let mut argv = vec![OsString::from("vibe-flow")];
    argv.extend(args.iter().map(OsString::from));
    vibe_flow::cli::run(cwd, &argv, &FlowEnv(env))
}
