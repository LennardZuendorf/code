//! `vibe flow`: the flow tool's argv/stdio adapter, byte-for-byte what `vibe-flow` does.
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

/// Runs the flow tool over `argv` (program name first) and writes its streams.
pub fn run_argv(argv: &[OsString]) -> u8 {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let (code, stdout, stderr) = vibe_flow::cli::run_embedded(
        &cwd,
        argv,
        &vibe_flow::paths::Process,
        Some(crate::payload::flow_embedding()),
    );
    let _ = std::io::stdout().write_all(&stdout);
    let _ = std::io::stderr().write_all(&stderr);
    code
}

/// `vibe flow <args…>`: the tail runs as `vibe-flow <args…>`.
pub fn flow(args: &[OsString]) -> u8 {
    let mut argv = vec![OsString::from("vibe-flow")];
    argv.extend_from_slice(args);
    run_argv(&argv)
}
