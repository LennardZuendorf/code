//! `vibe flow`: embedded flow argv/stdio adapter.
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use vibe_core::dirs::Env;
use vibe_core::exit;

/// Passes `args` to the flow tool; flow output reaches the writers byte for byte.
pub fn flow(args: &[OsString], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let Some(args) = args
        .iter()
        .map(|a| a.to_str())
        .collect::<Option<Vec<&str>>>()
    else {
        let _ = writeln!(err, "vibe: flow arguments must be valid unicode");
        return exit::USAGE;
    };
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let (code, stdout, stderr) = crate::flow::run_flow(&cwd, &args, &Env::from_process());
    let _ = out.write_all(&stdout);
    let _ = err.write_all(&stderr);
    code
}
