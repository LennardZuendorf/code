//! Shared fixtures for the vibe integration tests. Defined once; later tasks only read them.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]
pub mod git;
pub mod ws;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Output, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use vibe_core::testscratch::{Scratch, scratch};

/// What a process produced.
#[derive(Debug)]
pub struct Out {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl Out {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
}

// --- exec race -----------------------------------------------------------------------------
//
// A fixture writes a script (or copies the binary) and then execs it. On Linux the exec can
// fail with `ETXTBSY` — "text file busy" — which does not mean the file is broken: `fork`
// copies every open descriptor, so a thread that starts a child while another thread is still
// writing that file leaves a write descriptor on it in the child until the child's own exec
// closes it. Any exec in that window fails. Two mechanisms, both shared here:
//
//   * [`fork_lock`] closes the window: writing an executable and starting a process never
//     overlap, so no child can inherit a write descriptor on a file about to be exec'd.
//   * [`retry_text_file_busy`] covers what the lock cannot see (a grandchild exec'ing the
//     file, another process outside this test binary) with a bounded backoff.

/// Attempts an exec gets before a still-busy file is reported as a failure.
pub const EXEC_ATTEMPTS: u32 = 50;

static FORK_LOCK: Mutex<()> = Mutex::new(());

/// Held while a process is started and while an executable is written — never across a wait.
fn fork_lock() -> MutexGuard<'static, ()> {
    FORK_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// True when `e` says "some process still holds this file open for writing": `ETXTBSY` on
/// Linux and macOS, a sharing violation on Windows.
pub fn is_text_file_busy(e: &io::Error) -> bool {
    if e.kind() == io::ErrorKind::ExecutableFileBusy {
        return true;
    }
    cfg!(windows) && e.raw_os_error() == Some(32)
}

/// Runs `op` while it keeps failing with [`is_text_file_busy`], up to [`EXEC_ATTEMPTS`] times.
/// Any other error is returned immediately and unchanged, so a real failure still fails the test.
pub fn retry_text_file_busy<T, F: FnMut() -> io::Result<T>>(mut op: F) -> io::Result<T> {
    retry_bounded(&mut op, EXEC_ATTEMPTS, Duration::from_millis(1))
}

/// [`retry_text_file_busy`] with an explicit budget: `attempts` tries in total, `first` the
/// wait before the first retry, doubled after each one up to 50 ms.
pub fn retry_bounded<T, F: FnMut() -> io::Result<T>>(
    mut op: F,
    attempts: u32,
    first: Duration,
) -> io::Result<T> {
    let mut delay = first;
    let mut attempt = 1;
    loop {
        match op() {
            Err(e) if is_text_file_busy(&e) && attempt < attempts => {
                std::thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_millis(50));
                attempt += 1;
            }
            other => return other,
        }
    }
}

/// Starts `cmd` under [`fork_lock`].
pub fn spawn_guarded(cmd: &mut Command) -> io::Result<Child> {
    let _guard = fork_lock();
    cmd.spawn()
}

/// [`Command::output`], guarded and retried: the child is started only while no executable is
/// being written, and a `ETXTBSY` start is retried.
pub fn output(cmd: &mut Command) -> io::Result<Output> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    retry_text_file_busy(|| {
        let child = spawn_guarded(cmd)?;
        child.wait_with_output()
    })
}

/// [`output`] with `stdin` written to the child before it is waited on.
pub fn output_with_stdin(cmd: &mut Command, stdin: &[u8]) -> io::Result<Output> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    retry_text_file_busy(|| {
        let mut child = spawn_guarded(cmd)?;
        write_stdin(child.stdin.take(), stdin);
        child.wait_with_output()
    })
}

/// [`Command::status`], guarded and retried, with stdio inherited.
pub fn status(cmd: &mut Command) -> io::Result<ExitStatus> {
    retry_text_file_busy(|| {
        let mut child = spawn_guarded(cmd)?;
        child.wait()
    })
}

/// Writes the fixture's payload to `child`'s stdin, tolerating a child that stopped reading.
///
/// A hook legitimately exits before it reads stdin — a usage error, an early refusal, a fast
/// path — which closes the pipe while this write is still going. That `EPIPE` is the expected
/// outcome on the error paths these fixtures assert on, so it is absorbed and the test reaches
/// its real subject, the exit code. Every other write error stays loud: a blanket `let _ =`
/// would hide a genuinely broken fixture.
pub fn write_stdin(sink: Option<ChildStdin>, stdin: &[u8]) {
    use std::io::{ErrorKind, Write};
    let Some(mut pipe) = sink else {
        return;
    };
    match pipe.write_all(stdin) {
        Ok(()) => {}
        // The child closed its read end before the write — the outcome these fixtures assert on.
        Err(err) if err.kind() == ErrorKind::BrokenPipe => {}
        // A blanket `let _ =` here would hide a genuinely broken fixture.
        Err(err) => panic!("writing the fixture's stdin failed: {err}"),
    }
}

/// Writes `text` to `path`, creates the parents, and makes it executable — all before any
/// process can be started, so no child inherits a write descriptor on it.
pub fn write_exec(path: &Path, text: &str) {
    let _guard = fork_lock();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Copies the executable `src` to `path` and makes it executable, under the same lock as
/// [`write_exec`].
///
/// A debug `vibe` binary is ~110 MB and every fixture home used to get its own full
/// copy of it; a whole suite of those is what filled the disk. A hardlink shares the
/// inode, so the fixture still execs exactly those bytes and costs no blocks. The
/// linked path is read-and-exec only — writing through it would write the source.
/// Where linking is impossible (another filesystem) this falls back to a real copy.
pub fn copy_exec(src: &Path, path: &Path) {
    let _guard = fork_lock();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    if fs::hard_link(src, path).is_err() {
        fs::copy(src, path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}

/// A private copy of `src` at `path` that the fixture may break.
///
/// [`copy_exec`] links, so replacing the mode or the bytes through its path would
/// rewrite the build's own binary for every other test. Fixtures that deliberately
/// unexec or corrupt the binary take their own copy instead.
pub fn own_exec(src: &Path, path: &Path) {
    let _guard = fork_lock();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let _ = fs::remove_file(path);
    fs::copy(src, path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// A scratch `HOME` directory, reserved for this test and removed when it ends.
///
/// The reservation is a `Scratch`, so a clean exit removes the home and a killed run
/// leaves a record the next one reclaims. Before that, every home cost a `vibe-test-*`
/// directory per `Home::new` — 195 of them per suite run, none of them ever removed.
pub struct Home {
    pub dir: PathBuf,
    /// Keeps the reservation alive: `dir` lives inside it, and dropping it cleans up.
    _owner: Option<Scratch>,
}

/// Drops the Windows verbatim prefix that `fs::canonicalize` adds.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with(r"UNC\") => PathBuf::from(rest),
        _ => path,
    }
}

/// Re-renders `text` as canonical 2-space JSON ending in a newline.
fn canonical(text: &str) -> String {
    let value = vibe_core::json::parse(text).unwrap();
    let mut out = vibe_core::json::to_pretty(&value);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) {
    fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(target, at).unwrap();
}

#[cfg(not(unix))]
fn link(target: &Path, at: &Path) {
    fs::create_dir_all(at.parent().unwrap()).unwrap();
    if target.is_dir() {
        fs::create_dir_all(at).unwrap();
    } else {
        fs::copy(target, at).unwrap();
    }
}

impl Home {
    /// A fresh, empty home named after the test.
    pub fn new(name: &str) -> Home {
        let owner = scratch("vibe-test", name);
        let dir = (*owner).to_path_buf();
        Home {
            dir,
            _owner: Some(owner),
        }
    }

    /// A home at a path the fixture already owns; it has no cleanup of its own.
    pub fn at(dir: PathBuf) -> Home {
        let dir = fs::canonicalize(&dir).map(plain).unwrap_or(dir);
        Home { dir, _owner: None }
    }

    /// The path `rel` under the home.
    pub fn path(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }

    /// `rel` rendered the way the product prints a path on this host: `rel` may be written
    /// with `/`, and `PathBuf` keeps those bytes — but the product builds its paths by joining
    /// components, so on Windows it prints `\`. Compare shown strings, not path literals.
    pub fn shown(&self, rel: &str) -> String {
        self.path(rel)
            .to_string_lossy()
            .replace('/', std::path::MAIN_SEPARATOR_STR)
    }

    /// The store directory as a child `vibe` process resolves it here: `%APPDATA%\vibe` on
    /// Windows (`run` points `APPDATA` at `<home>/AppData/Roaming`), `~/.config/vibe` elsewhere.
    pub fn store_rel(&self) -> &'static str {
        if cfg!(windows) {
            "AppData/Roaming/vibe"
        } else {
            ".config/vibe"
        }
    }

    /// Writes `text` to `rel` under the home, creating parents.
    pub fn write(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Writes the executable `text` to `rel` under the home and returns its path. Use this —
    /// never [`Home::write`] plus a later `set_permissions` — for anything that will be exec'd:
    /// it closes the write-descriptor window that makes exec fail with `ETXTBSY`.
    pub fn write_exec(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.path(rel);
        write_exec(&path, text);
        path
    }

    /// Writes `json` to `rel` in canonical 2-space form ending in a newline.
    pub fn write_json(&self, rel: &str, json: &str) {
        self.write(rel, &canonical(json));
    }

    /// Reads `rel` under the home as text.
    pub fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap()
    }

    /// The directory first on the default `PATH`; `fake_claude` installs its script here.
    pub fn bin_dir(&self) -> PathBuf {
        let dir = self.path("bin");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn default_path(&self) -> std::ffi::OsString {
        let mut dirs = vec![self.bin_dir()];
        #[cfg(unix)]
        dirs.extend([PathBuf::from("/usr/bin"), PathBuf::from("/bin")]);
        #[cfg(windows)]
        if let Some(real) = std::env::var_os("PATH") {
            dirs.extend(
                std::env::split_paths(&real)
                    .filter(|d| d.to_string_lossy().to_lowercase().contains("system32")),
            );
        }
        std::env::join_paths(dirs).unwrap()
    }

    fn run(&self, args: &[&str], env: &[(&str, &str)], path: std::ffi::OsString) -> Out {
        self.run_in(&self.dir, args, env, path)
    }

    fn run_in(
        &self,
        cwd: &Path,
        args: &[&str],
        env: &[(&str, &str)],
        path: std::ffi::OsString,
    ) -> Out {
        let mut cmd = self.command_in(cwd, args, env, path);
        let o = output(&mut cmd).unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: o.stdout,
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }

    /// Like [`Home::run_in`], with `stdin` written to the child: the dialogue's answers.
    fn run_in_with_stdin(
        &self,
        cwd: &Path,
        args: &[&str],
        env: &[(&str, &str)],
        path: std::ffi::OsString,
        stdin: &str,
    ) -> Out {
        let mut cmd = self.command_in(cwd, args, env, path);
        let o = output_with_stdin(&mut cmd, stdin.as_bytes()).unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: o.stdout,
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }

    /// The clean-environment `vibe` command used by every run method.
    fn command_in(
        &self,
        cwd: &Path,
        args: &[&str],
        env: &[(&str, &str)],
        path: std::ffi::OsString,
    ) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vibe"));
        cmd.args(args)
            .current_dir(cwd)
            .env_clear()
            .env("PATH", path)
            .env("HOME", &self.dir)
            .env("LC_ALL", "C")
            .env("TZ", "UTC");
        #[cfg(windows)]
        {
            cmd.env("USERPROFILE", &self.dir)
                .env("APPDATA", self.dir.join("AppData").join("Roaming"))
                .env("LOCALAPPDATA", self.dir.join("AppData").join("Local"));
            for key in ["SystemRoot", "PATHEXT"] {
                if let Some(v) = std::env::var_os(key) {
                    cmd.env(key, v);
                }
            }
        }
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd
    }

    /// Runs `vibe` with a clean environment plus `HOME` and `env`, in the home directory.
    /// `PATH` is `<home>/bin` plus the system directories only, so a real harness CLI is never reached.
    pub fn vibe(&self, args: &[&str], env: &[(&str, &str)]) -> Out {
        self.run(args, env, self.default_path())
    }

    /// Like [`Home::vibe`], run in `cwd` instead of the home directory.
    pub fn vibe_in(&self, cwd: &Path, args: &[&str], env: &[(&str, &str)]) -> Out {
        self.run_in(cwd, args, env, self.default_path())
    }

    /// Like [`Home::vibe`], with `stdin` written to the child (the interactive dialogue).
    pub fn vibe_with_stdin(&self, args: &[&str], env: &[(&str, &str)], stdin: &str) -> Out {
        self.run_in_with_stdin(&self.dir, args, env, self.default_path(), stdin)
    }

    /// Like [`Home::vibe`], with `prefix` prepended to the default `PATH`.
    pub fn vibe_with_path(&self, args: &[&str], env: &[(&str, &str)], prefix: &Path) -> Out {
        let mut dirs = vec![prefix.to_path_buf()];
        dirs.extend(std::env::split_paths(&self.default_path()));
        self.run(args, env, std::env::join_paths(dirs).unwrap())
    }

    /// Like [`Home::vibe`], but inherits the real `PATH`. End-to-end tests only
    /// (they need the real `claude`, `codex`, `droid`, `node`); any other test must use [`Home::vibe`].
    pub fn vibe_real_path(&self, args: &[&str], env: &[(&str, &str)]) -> Out {
        self.run(args, env, std::env::var_os("PATH").unwrap_or_default())
    }

    /// The calls the fake `claude` logged: one argv vector per call (without the program name).
    pub fn claude_calls(&self) -> Vec<Vec<String>> {
        let Ok(log) = fs::read_to_string(self.path("claude-argv.log")) else {
            return Vec::new();
        };
        log.lines()
            .map(|line| {
                line.split_terminator('\u{1f}')
                    .map(str::to_string)
                    .collect()
            })
            .collect()
    }

    /// Calls that may change host state; native plugin listings remain available through `claude_calls`.
    pub fn claude_mutating_calls(&self) -> Vec<Vec<String>> {
        self.claude_calls()
            .into_iter()
            .filter(|call| call.as_slice() != ["plugin", "list"])
            .collect()
    }

    /// The stdin each `plugin configure` call of [`fake_claude_with_stdin`] received, one entry per call.
    pub fn claude_stdin(&self) -> Vec<String> {
        fs::read_to_string(self.path("claude-stdin.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// The calls the fake `codex` or `droid` (see [`fake_host`]) logged, one argv vector per call.
    pub fn host_calls(&self, id: &str) -> Vec<Vec<String>> {
        let Ok(log) = fs::read_to_string(self.path(&format!("{id}-argv.log"))) else {
            return Vec::new();
        };
        log.lines()
            .map(|line| {
                line.split_terminator('\u{1f}')
                    .map(str::to_string)
                    .collect()
            })
            .collect()
    }

    /// Calls that may change host state; use `host_calls` to inspect native listings too.
    pub fn host_mutating_calls(&self, id: &str) -> Vec<Vec<String>> {
        self.host_calls(id)
            .into_iter()
            .filter(|call| {
                call.as_slice() != ["plugin", "list"]
                    && call.as_slice() != ["plugin", "marketplace", "list"]
            })
            .collect()
    }

    /// The directory each call of the fake `claude`, `codex` or `droid` ran in, in call order.
    pub fn host_cwds(&self, id: &str) -> Vec<PathBuf> {
        fs::read_to_string(self.path(&format!("{id}-cwd.log")))
            .unwrap_or_default()
            .lines()
            .map(PathBuf::from)
            .collect()
    }

    /// A home holding a valid store: stdio and http servers, a disabled one, a
    /// codex-only one, root instructions and one skill.
    pub fn with_store(name: &str) -> Home {
        let home = Home::new(name);
        home.write_json(
            ".config/vibe/store.json",
            r#"{"v":1,"harnesses":{"codex":{"enabled":true}},"skills":{"sources":[]}}"#,
        );
        home.write_json(
            ".config/vibe/mcp.json",
            r#"{"mcpServers":{
              "local":{"type":"stdio","command":"npx","args":["-y","some-server"],"env":{"LOG_LEVEL":"debug","API_TOKEN":"${VIBE_LOCAL_API_TOKEN}"}},
              "remote":{"type":"http","url":"https://mcp.example.com/mcp","headers":{"Authorization":"${VIBE_REMOTE_AUTHORIZATION}"}},
              "off":{"command":"off-server","enabled":false},
              "codex-only":{"command":"codex-server","harnesses":["codex"]}
            }}"#,
        );
        home.write(
            ".config/vibe/AGENTS.md",
            "# Global rules\n\nUse the shared tools.\n",
        );
        home.write(
            ".config/vibe/skills/a/SKILL.md",
            "---\nname: a\ndescription: Skill a.\n---\n\nBody.\n",
        );
        home
    }

    /// A home shaped like the owner's real machine (design section 1, "Observed"):
    /// third-party hooks in every harness, user MCP entries everywhere, a symlinked
    /// instruction file, mixed real and foreign-symlink skills, literal keys.
    pub fn real_shaped(name: &str) -> Home {
        let home = Home::new(name);
        let opencode_rules = "# Global rules\n\nPrefer serena, context7, exa, indexed.\n";
        home.write(".config/opencode/AGENTS.md", opencode_rules);
        home.write_json(
            ".config/opencode/opencode.json",
            r#"{"$schema":"https://opencode.ai/config.json","mcp":{"user-oc":{"type":"local","command":["oc-server"]}}}"#,
        );
        link(
            &home.path(".config/opencode/AGENTS.md"),
            &home.path(".claude/AGENTS.md"),
        );
        home.write(
            ".codex/AGENTS.md",
            "# Global rules\n\nA drifted copy of the rules.\n",
        );

        home.write(
            ".agents/skills/hub-skill/SKILL.md",
            "---\nname: hub-skill\ndescription: From the hub.\n---\n",
        );
        home.write(
            ".claude/skills/own-skill/SKILL.md",
            "---\nname: own-skill\ndescription: A real directory.\n---\n",
        );
        home.write(
            ".claude/skills/other-real/SKILL.md",
            "---\nname: other-real\ndescription: Another real directory.\n---\n",
        );
        link(
            &home.path(".agents/skills/hub-skill"),
            &home.path(".claude/skills/hub-skill"),
        );
        link(
            &home.path(".agents/skills/hub-skill"),
            &home.path(".claude/skills/foreign-link"),
        );

        home.write_json(
            ".claude/settings.json",
            r#"{"model":"opus","hooks":{"SessionStart":[{"matcher":"startup","hooks":[{"type":"command","command":"/opt/thirdparty/bin/hook session-start","timeout":5}]}],"Stop":[{"hooks":[{"type":"command","command":"/opt/thirdparty/bin/hook stop"}]}]}}"#,
        );
        home.write_json(
            ".claude.json",
            r#"{"numStartups":7,"mcpServers":{"grafana":{"type":"http","url":"https://grafana.example.com/mcp"},"yab-browser":{"type":"stdio","command":"yab-mcp","args":[]}}}"#,
        );

        home.write(
            ".codex/config.toml",
            "model = \"gpt-5\"\n\n[projects.\"/x\"]\ntrust_level = \"trusted\"\n\n[mcp_servers.github]\ncommand = \"github-mcp\"\nargs = [\"stdio\"]\n",
        );
        home.write_json(
            ".codex/hooks.json",
            r#"{"hooks":{"SessionStart":[{"matcher":"startup|resume","hooks":[{"type":"command","command":"orca-hook session-start","timeout":10}]}]}}"#,
        );

        home.write_json(
            ".factory/mcp.json",
            r#"{"mcpServers":{"mesh":{"type":"stdio","command":"mesh-mcp","args":["serve"]}}}"#,
        );
        home.write_json(
            ".factory/hooks.json",
            r#"{"hooks":{"SessionStart":[{"matcher":"startup","hooks":[{"type":"command","command":"superset-hook notify","timeout":10}]}]}}"#,
        );

        home.write_json(
            ".config/agent-stack/mcp.json",
            r#"{"mcpServers":{
              "exa":{"type":"stdio","command":"exa-mcp","args":[],"env":{"EXA_API_KEY":"sk-test-FAKE-exa"}},
              "context7":{"type":"http","url":"https://context7.example.com/mcp","headers":{"CONTEXT7_API_KEY":"sk-test-FAKE-c7"}},
              "indexed":{"type":"http","url":"https://indexed.example.com/mcp?api_key=sk-test-FAKE-url&mode=fast"},
              "serena":{"type":"stdio","command":"serena","args":["start-mcp-server"]}
            }}"#,
        );
        home
    }
}

/// Installs a fake `claude` executable in `<home>/bin` (first on the default `PATH`) and
/// returns that directory. Each call appends one line to `<home>/claude-argv.log`: its
/// arguments, each followed by the unit separator (read it with [`Home::claude_calls`]).
/// A call whose `mcp add-json`/`mcp remove` name equals `$FAKE_FAIL_NAME` exits with `$FAKE_EXIT`.
#[cfg(unix)]
pub fn fake_claude(home: &Home) -> PathBuf {
    install_fake_claude(home, false)
}

/// [`fake_claude`] that also logs the stdin of each `plugin configure` call to
/// `<home>/claude-stdin.log` (read it with [`Home::claude_stdin`]) and fails that call with
/// `$FAKE_CONFIGURE_EXIT` when set.
#[cfg(unix)]
pub fn fake_claude_with_stdin(home: &Home) -> PathBuf {
    install_fake_claude(home, true)
}

#[cfg(unix)]
fn install_fake_claude(home: &Home, stdin_log: bool) -> PathBuf {
    let dir = home.bin_dir();
    let log = home.path("claude-argv.log");
    let configure = if stdin_log {
        format!(
            "if [ \"$1\" = plugin ] && [ \"$2\" = configure ]; then\n\
             \x20 cat >> '{stdin}'\n\
             \x20 printf '\\n' >> '{stdin}'\n\
             \x20 if [ -n \"$FAKE_CONFIGURE_EXIT\" ]; then echo 'configure refused' >&2; exit \"$FAKE_CONFIGURE_EXIT\"; fi\n\
             fi\n",
            stdin = home.path("claude-stdin.log").display()
        )
    } else {
        String::new()
    };
    let script = format!(
        "#!/bin/sh\n\
         printf '%s\\037' \"$@\" >> '{log}'\n\
         printf '\\n' >> '{log}'\n\
         pwd >> '{cwd}'\n\
         {configure}\
         if [ -n \"$FAKE_FAIL_MATCH\" ]; then case \" $* \" in *\" $FAKE_FAIL_MATCH \"*) echo 'fixture failure' >&2; exit 1;; esac; fi\n\
         if [ \"$1\" = mcp ]; then\n\
         \x20 case \"$2\" in\n\
         \x20   add-json|remove)\n\
         \x20     shift 2\n\
         \x20     while [ \"$#\" -gt 0 ]; do\n\
         \x20       case \"$1\" in --scope) shift 2;; -*) shift;; *) break;; esac\n\
         \x20     done\n\
         \x20     if [ -n \"$FAKE_FAIL_NAME\" ] && [ \"$1\" = \"$FAKE_FAIL_NAME\" ]; then exit \"${{FAKE_EXIT:-1}}\"; fi;;\n\
         \x20 esac\n\
         fi\n\
         if [ \"$1\" = plugin ]; then\n\
         \x20 case \"$2\" in\n\
         \x20   list) [ ! -f '{live}' ] || cat '{live}';;\n\
         \x20   install) printf '%s\\n' \"$3\" >> '{live}';;\n\
         \x20   uninstall) if [ -f '{live}' ]; then grep -Fvx -- \"$3\" '{live}' > '{live}.tmp' || :; mv '{live}.tmp' '{live}'; [ -s '{live}' ] || rm -f '{live}'; fi;;\n\
         \x20 esac\n\
         fi\n\
         exit 0\n",
        live = home.path("claude-live-plugins").display(),
        log = log.display(),
        cwd = home.path("claude-cwd.log").display(),
    );
    let bin = dir.join("claude");
    write_exec(&bin, &script);
    dir
}

/// Installs a fake host CLI named `id` (`codex`, `droid`; also `claude` for plugin calls only,
/// use [`fake_claude`] for the MCP-aware one) in `<home>/bin`. Each call appends one line to
/// `<home>/<id>-argv.log` (read it with [`Home::host_calls`]). The fake exits 1 with a message
/// on stderr when `$FAKE_FAIL_HOSTS` (comma separated ids) names it, or when `$FAKE_FAIL_MATCH`
/// is one of its arguments (then it prints `$FAKE_FAIL_TEXT` when set).
#[cfg(unix)]
pub fn fake_host(home: &Home, id: &str) -> PathBuf {
    let dir = home.bin_dir();
    let log = home.path(&format!("{id}-argv.log"));
    let script = format!(
        "#!/bin/sh\n\
         printf '%s\\037' \"$@\" >> '{log}'\n\
         printf '\\n' >> '{log}'\n\
         pwd >> '{cwd}'\n\
         case \",$FAKE_FAIL_HOSTS,\" in *,{id},*) echo \"{id} exploded\" >&2; exit 1;; esac\n\
         if [ -n \"$FAKE_FAIL_MATCH\" ]; then case \" $* \" in *\" $FAKE_FAIL_MATCH \"*) echo \"${{FAKE_FAIL_TEXT:-{id}: $FAKE_FAIL_MATCH failed}}\" >&2; exit 1;; esac; fi\n\
         if [ \"$1\" = plugin ] && [ \"$2\" = marketplace ] && [ \"$3\" = list ]; then\n\
           if [ \"{id}\" = droid ]; then\n\
             if [ -f '{market}' ]; then printf 'MARKETPLACE              SOURCE                                     PLUGINS  DISPLAY NAME\\nclaude-plugins-official  github:anthropics/claude-plugins-official      316  —\\n'; else echo 'No marketplaces registered.'; fi\n\
           elif [ \"{id}\" = omp ]; then\n\
             if [ -f '{market}' ]; then printf 'Configured Marketplaces:\\n  claude-plugins-official  https://github.com/anthropics/claude-plugins-official.git\\n'; else echo 'No marketplaces configured'; fi\n\
           fi\n\
           exit 0\n\
         fi\n\
         if [ \"$1\" = plugin ] && [ \"$2\" = marketplace ] && [ \"$3\" = add ] && [ \"$4\" = https://github.com/anthropics/claude-plugins-official.git ]; then\n\
           if [ -f '{market}' ] && [ \"{id}\" = droid ]; then echo 'Error: Marketplace already exists' >&2; exit 1; fi\n\
           touch '{market}'\n\
           if [ \"{id}\" = omp ]; then mkdir -p '{omp_dir}'; printf '%s\\n' '{{\"marketplaces\":[{{\"name\":\"claude-plugins-official\",\"sourceUri\":\"https://github.com/anthropics/claude-plugins-official.git\"}}]}}' > '{omp_registry}'; fi\n\
         fi\n\
         if [ \"$1\" = plugin ] && [ \"$2\" = marketplace ] && [ \"$3\" = remove ] && [ \"$4\" = claude-plugins-official ]; then rm -f '{market}'; if [ \"{id}\" = omp ]; then rm -f '{omp_registry}'; rmdir '{omp_dir}' 2>/dev/null || :; fi; fi\n\
         if [ \"$1\" = plugin ]; then\n\
         \x20 case \"$2\" in\n\
         \x20   list) [ ! -f '{live}' ] || cat '{live}';;\n\
         \x20   install|add) printf '%s\\n' \"$3\" >> '{live}';;\n\
         \x20   uninstall|remove) if [ -f '{live}' ]; then grep -Fvx -- \"$3\" '{live}' > '{live}.tmp' || :; mv '{live}.tmp' '{live}'; [ -s '{live}' ] || rm -f '{live}'; fi;;\n\
         \x20 esac\n\
         fi\n\
         exit 0\n",
        omp_dir = home.path(".omp").display(),
        omp_registry = home.path(".omp/marketplaces.json").display(),
        market = dir.join(format!("{id}-official-marketplace")).display(),
        live = home.path(&format!("{id}-live-plugins")).display(),
        log = log.display(),
        cwd = home.path(&format!("{id}-cwd.log")).display(),
    );
    write_exec(&dir.join(id), &script);
    dir
}

/// The fake `claude` plus fake `codex` and `droid`: every host CLI a plugin install calls.
#[cfg(unix)]
pub fn fake_all(home: &Home) -> PathBuf {
    fake_host(home, "codex");
    fake_host(home, "droid");
    fake_host(home, "omp");
    fake_host(home, "hermes");
    fake_claude(home)
}
