//! The command line: clap for the shape, a hand-rolled leading-option scan for
//! `policy --vibe-dir` (mirrors `commands/policy.mjs`'s `parseLeadingOptions`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand};
use serde_json::{Value, json};

use crate::cmd::{self, Outcome};
use crate::hook;
use crate::paths::{Env, FlowPaths};
use crate::{agents_md, doctor, doctrine, emit, init, orders};

const VIBE_DIR_FLAG: &str = "--vibe-dir";

/// The vibe flow tool: cursor, write policy and state machine.
#[derive(Parser, Debug)]
#[command(name = "vibe-flow", version, about, arg_required_else_help = true)]
struct Cli {
    /// Project root; skips discovery.
    #[arg(long, value_name = "DIR", global = true)]
    root: Option<PathBuf>,
    /// Shipped flow data home; skips discovery.
    #[arg(long, value_name = "DIR", global = true)]
    vibe_dir: Option<PathBuf>,
    /// Accepted for the engine's CLI shape; unused.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Read or write the flow cursor.
    State {
        #[command(subcommand)]
        command: StateCommand,
    },
    /// Query the write policy.
    Policy {
        #[command(subcommand)]
        command: PolicyCommand,
    },
    /// Run one hook event over the stdin payload (the platform's exit-code
    /// convention: 0 pass or degrade, 2 block).
    Hook {
        /// The event name, e.g. `pre-tool-use-guard` or `stop-gate`.
        event: Option<String>,
    },
    /// Print the per-turn orders for the cursor's state (or the given state).
    Orders {
        /// The state to resolve; defaults to the cursor.
        state: Option<String>,
    },
    /// Print the conductor's position: state, next, delegate, tier, artifact.
    Status,
    /// Print the subagent prompt for the cursor's state.
    Dispatch,
    /// Print the working-model doctrine.
    Doctrine,
    /// Report on the install (warn-only; always exits 0).
    Doctor,
    /// Print the inject payload for the live cursor.
    Emit,
    /// Write the provider manifest and seed the payload.
    Init,
    /// Render the flow's own managed content.
    Render {
        #[command(subcommand)]
        command: RenderCommand,
    },
    /// Run an independent review of the candidate: `review [start] [--host <id>]
    /// [--base <ref>] [--worktree <path>]... [--feature <name>] [--record]
    /// [--continue] [--json]`, `review fetch <run_id> [--wait <s>]`, or `review
    /// dismiss <finding_id>... [--feature <name>] [--json]`. Exits 0
    /// clean, 1 blocking, 2 usage, 3 incomplete. It parses its own arguments
    /// before clap sees them, so this variant only carries the help text.
    Review {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<OsString>,
    },
}

#[derive(Subcommand, Debug)]
enum RenderCommand {
    /// The standalone AGENTS.md block (owner `flow`).
    AgentsMd {
        /// Write the block into AGENTS.md and the ordered fragment.
        #[arg(long)]
        write: bool,
        /// Exit 1 when the block is missing or drifted (CI).
        #[arg(long)]
        check: bool,
    },
}

#[derive(Subcommand, Debug)]
enum StateCommand {
    /// Print the full worktree candidate identity without a commit.
    Candidate,
    /// Record an untrusted TaskBrief/TaskResult pair at the expected revision.
    TaskResult {
        expected_revision: u64,
        brief: String,
        result: String,
    },
    /// Recover damaged current bytes into a new unapproved idle run.
    Recover {
        expected_digest: String,
        run_id: String,
        plan_digest: String,
        scope_digest: String,
    },
    /// Explicitly adopt revision-checked v2 state.
    Upgrade {
        run_id: String,
        plan_digest: String,
        scope_digest: String,
    },
    /// Apply a v1 TransitionRequest JSON document.
    Transition { request: String },
    /// Print the resolved cursor as pretty JSON.
    Get,
    /// Write the cursor: `set <flow.phase> [feature] [--confirm]`.
    Set {
        /// The target state, e.g. `feature.impl` or `idle`.
        target: Option<String>,
        /// The feature to attach; carried forward when omitted.
        feature: Option<String>,
        /// Approve a gated edge (`gates` in the machine). Without it the write
        /// is refused; there is no override.
        #[arg(long)]
        confirm: bool,
    },
}

#[derive(Subcommand, Debug)]
enum PolicyCommand {
    /// Print the verdict for writing <PATH> now (a refusal exits 2).
    Decide {
        /// The path to check.
        path: Option<String>,
        /// The state to check against; defaults to the cursor.
        state: Option<String>,
        /// The caller: `root` or `delegate`; an `actor` arm needs one.
        #[arg(long)]
        actor: Option<String>,
    },
    /// The same verdict as `decide`, but a refusal exits 1.
    Check {
        /// The path to check.
        path: Option<String>,
        /// The state to check against; defaults to the cursor.
        state: Option<String>,
        /// The caller: `root` or `delegate`; an `actor` arm needs one.
        #[arg(long)]
        actor: Option<String>,
    },
    /// Print the loaded rules.
    List,
    /// Print the `{{invariants}}` prose.
    Render,
}

/// Parses and runs one invocation. `argv` includes the program name.
pub fn run(cwd: &Path, argv: &[OsString], env: &dyn Env) -> (u8, Vec<u8>, Vec<u8>) {
    run_embedded(cwd, argv, env, None)
}

/// [`run`] with the flow data the host binary embeds, used by a repository that has none.
pub fn run_embedded(
    cwd: &Path,
    argv: &[OsString],
    env: &dyn Env,
    embedded: Option<crate::paths::Embedded>,
) -> (u8, Vec<u8>, Vec<u8>) {
    let args: Vec<OsString> = argv.iter().skip(1).cloned().collect();
    if let Some((globals, rest)) = review_split(&args) {
        // `review` answers 2 for usage errors, which clap's mapping to 1 cannot.
        let outcome = cmd::review::run(cwd, &globals, &rest, env);
        return (
            outcome.code,
            outcome.stdout.into_bytes(),
            outcome.stderr.into_bytes(),
        );
    }
    let (args, leading_vibe_dir) = presplit(&args);
    let program = argv
        .first()
        .cloned()
        .unwrap_or_else(|| OsString::from("vibe-flow"));
    let parsed = match Cli::try_parse_from(std::iter::once(program).chain(args)) {
        Ok(parsed) => parsed,
        Err(err) => {
            // clap answers 2 for every usage error, and this platform reads 2 as
            // BLOCK: a mistyped hook invocation would deny the tool call the
            // hook exists to check. `--help`/`--version` are the only errors
            // clap reports on stdout, and they keep their 0; every usage error
            // answers 1, which is what the engine's CLI does for an unknown
            // subcommand and for an unexpected error.
            let code = u8::from(err.use_stderr());
            let _ = err.print();
            return (code, Vec::new(), Vec::new());
        }
    };
    let _ = parsed.json;
    let vibe_dir = leading_vibe_dir
        .map(PathBuf::from)
        .or_else(|| parsed.vibe_dir.clone());
    let mut paths = FlowPaths::resolve(parsed.root.as_deref(), vibe_dir.as_deref(), cwd, env);
    if let Some(embedded) = embedded {
        paths = paths.with_embedded(embedded);
    }
    let outcome = dispatch(&paths, parsed.command);
    (
        outcome.code,
        outcome.stdout.into_bytes(),
        outcome.stderr.into_bytes(),
    )
}

fn dispatch(paths: &FlowPaths, command: Command) -> Outcome {
    match command {
        Command::State { command } => match command {
            StateCommand::Candidate => {
                let exclusions = json!([".vibe/run/flow", "target"]);
                crate::runtime::outcome(crate::candidate::snapshot(paths.root()).map(|digest| {
                    json!({"candidate_digest": digest, "source": "agent", "exclusions": exclusions})
                }))
            }
            StateCommand::TaskResult {
                expected_revision,
                brief,
                result,
            } => crate::runtime::outcome(parse(&brief).and_then(|brief| {
                parse(&result).and_then(|result| {
                    crate::runtime::record_task(paths, expected_revision, &brief, &result)
                })
            })),
            StateCommand::Recover {
                expected_digest,
                run_id,
                plan_digest,
                scope_digest,
            } => crate::runtime::outcome(crate::runtime::recover(
                paths,
                &expected_digest,
                &run_id,
                &plan_digest,
                &scope_digest,
            )),
            StateCommand::Upgrade {
                run_id,
                plan_digest,
                scope_digest,
            } => crate::runtime::outcome(crate::runtime::upgrade(
                paths,
                &run_id,
                &plan_digest,
                &scope_digest,
            )),
            StateCommand::Transition { request } => crate::runtime::outcome(
                parse(&request).and_then(|request| crate::runtime::transition(paths, &request)),
            ),
            StateCommand::Get => cmd::state::run_get(paths),
            StateCommand::Set {
                target,
                feature,
                confirm,
            } => cmd::state::run_set(paths, target.as_deref(), feature.as_deref(), confirm),
        },
        Command::Policy { command } => match command {
            PolicyCommand::Decide { path, state, actor } => cmd::policy::run_with_actor(
                paths,
                cmd::policy::Sub::Decide,
                &operands(path, state),
                actor.as_deref(),
            ),
            PolicyCommand::Check { path, state, actor } => cmd::policy::run_with_actor(
                paths,
                cmd::policy::Sub::Check,
                &operands(path, state),
                actor.as_deref(),
            ),
            PolicyCommand::List => cmd::policy::run(paths, cmd::policy::Sub::List, &[]),
            PolicyCommand::Render => cmd::policy::run(paths, cmd::policy::Sub::Render, &[]),
        },
        Command::Hook { event } => {
            // The composition events and an absent name read no stdin: a
            // nameless or unknown hook launched from a terminal must not block
            // on EOF. Only the ported events read the payload.
            match event.as_deref() {
                Some(name @ (hook::GUARD | hook::STOP | hook::PROMPT | hook::SESSION_START)) => {
                    hook::run(paths, name, &hook::read_stdin())
                }
                _ => Outcome::new(0, String::new(), String::new()),
            }
        }
        Command::Review { args } => {
            let globals = cmd::review::Globals {
                root: Some(paths.root().to_path_buf()),
                vibe_dir: Some(paths.data_dir().to_path_buf()),
                json: false,
            };
            cmd::review::run(paths.root(), &globals, &args, &crate::paths::Process)
        }
        Command::Orders { state } => orders::run(paths, state.as_deref()),
        Command::Status => crate::status::run(paths),
        Command::Dispatch => crate::dispatch::run(paths),
        Command::Doctrine => doctrine::run(paths),
        Command::Doctor => doctor::run(paths, &doctor::Options::default()),
        Command::Emit => emit::run(paths),
        Command::Init => init::run(paths),
        Command::Render { command } => match command {
            RenderCommand::AgentsMd { write, check } => {
                if write && check {
                    return Outcome::new(
                        1,
                        String::new(),
                        "render: ERROR — pass either --write or --check, not both\n".to_string(),
                    );
                }
                let mode = if write {
                    agents_md::Mode::Write
                } else if check {
                    agents_md::Mode::Check
                } else {
                    agents_md::Mode::Print
                };
                agents_md::run(paths, mode)
            }
        },
    }
}

fn operands(path: Option<String>, state: Option<String>) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(path) = path {
        args.push(path);
    }
    if let Some(state) = state {
        args.push(state);
    }
    args
}

/// One JSON document from an argv operand. Malformed input is a named error,
/// never a panic and never a silent empty default.
fn parse(document: &str) -> Result<Value, String> {
    serde_json::from_str(document).map_err(|err| format!("invalid JSON document: {err}"))
}

/// Pulls a leading `--vibe-dir <dir>` / `--vibe-dir=<dir>` off the arguments
/// that follow `policy`: leading-only, repeats allowed (last wins), and a flag
/// with no value is dropped rather than treated as an error.
fn parse_leading_options(args: &[OsString]) -> (Vec<OsString>, Option<String>) {
    let mut rest: Vec<OsString> = args.to_vec();
    let mut vibe_dir: Option<String> = None;
    while !rest.is_empty() {
        let head = rest[0].to_string_lossy().into_owned();
        if head == VIBE_DIR_FLAG {
            rest.remove(0);
            if !rest.is_empty() {
                let value = rest.remove(0).to_string_lossy().into_owned();
                if !value.is_empty() {
                    vibe_dir = Some(value);
                }
            }
            continue;
        }
        if let Some(value) = head.strip_prefix(&format!("{VIBE_DIR_FLAG}=")) {
            rest.remove(0);
            if !value.is_empty() {
                vibe_dir = Some(value.to_string());
            }
            continue;
        }
        break;
    }
    (rest, vibe_dir)
}

/// When the subcommand after the leading global flags is `review`, the global
/// flags and everything after the word `review`.
fn review_split(args: &[OsString]) -> Option<(cmd::review::Globals, Vec<OsString>)> {
    let mut globals = cmd::review::Globals::default();
    let mut index = 0;
    while index < args.len() {
        let token = args[index].to_string_lossy().into_owned();
        match token.as_str() {
            "--root" | VIBE_DIR_FLAG => {
                let value = args.get(index + 1).map(PathBuf::from);
                if token == "--root" {
                    globals.root = value;
                } else {
                    globals.vibe_dir = value;
                }
                index += 2;
            }
            "--json" => {
                globals.json = true;
                index += 1;
            }
            _ => {
                if let Some(v) = token.strip_prefix("--root=") {
                    globals.root = Some(PathBuf::from(v));
                } else if let Some(v) = token.strip_prefix(&format!("{VIBE_DIR_FLAG}=")) {
                    globals.vibe_dir = Some(PathBuf::from(v));
                } else {
                    break;
                }
                index += 1;
            }
        }
    }
    (index < args.len() && args[index].to_string_lossy() == "review")
        .then(|| (globals, args[index + 1..].to_vec()))
}

/// Splits the leading global flags from the subcommand and applies
/// [`parse_leading_options`] when that subcommand is `policy`.
fn presplit(args: &[OsString]) -> (Vec<OsString>, Option<String>) {
    let mut index = 0;
    while index < args.len() {
        let token = args[index].to_string_lossy().into_owned();
        if token == "--root" || token == VIBE_DIR_FLAG {
            index += 2;
            continue;
        }
        if token.starts_with("--root=") || token.starts_with(&format!("{VIBE_DIR_FLAG}=")) {
            index += 1;
            continue;
        }
        if token == "--json" {
            index += 1;
            continue;
        }
        break;
    }
    if index < args.len() && args[index].to_string_lossy() == "policy" {
        let (rest, vibe_dir) = parse_leading_options(&args[index + 1..]);
        let mut out: Vec<OsString> = args[..=index].to_vec();
        out.extend(rest);
        return (out, vibe_dir);
    }
    (args.to_vec(), None)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::{parse_leading_options, presplit};
    use std::ffi::OsString;

    fn args(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    fn strings(items: &[OsString]) -> Vec<String> {
        items
            .iter()
            .map(|item| item.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn leading_options_take_the_last_value_and_stop_at_the_first_operand() {
        let (rest, dir) =
            parse_leading_options(&args(&["--vibe-dir", "/a", "--vibe-dir=/b", "decide", "p"]));
        assert_eq!(strings(&rest), ["decide", "p"]);
        assert_eq!(dir.as_deref(), Some("/b"));
    }

    #[test]
    fn a_leading_option_with_no_value_is_dropped() {
        let (rest, dir) = parse_leading_options(&args(&["--vibe-dir"]));
        assert!(rest.is_empty());
        assert_eq!(dir, None);
    }

    #[test]
    fn an_empty_leading_value_is_ignored() {
        let (rest, dir) = parse_leading_options(&args(&["--vibe-dir=", "list"]));
        assert_eq!(strings(&rest), ["list"]);
        assert_eq!(dir, None);
    }

    #[test]
    fn options_after_the_subcommand_are_left_alone() {
        let (rest, dir) = parse_leading_options(&args(&["decide", "--vibe-dir", "/a"]));
        assert_eq!(strings(&rest), ["decide", "--vibe-dir", "/a"]);
        assert_eq!(dir, None);
    }

    #[test]
    fn presplit_only_touches_the_policy_subcommand() {
        let (out, dir) = presplit(&args(&["state", "get"]));
        assert_eq!(strings(&out), ["state", "get"]);
        assert_eq!(dir, None);

        let (out, dir) = presplit(&args(&[
            "--root",
            "/r",
            "policy",
            "--vibe-dir",
            "/p",
            "list",
        ]));
        assert_eq!(strings(&out), ["--root", "/r", "policy", "list"]);
        assert_eq!(dir.as_deref(), Some("/p"));
    }

    #[test]
    fn presplit_does_not_mistake_a_value_for_the_subcommand() {
        let (out, dir) = presplit(&args(&["--root", "policy", "state", "get"]));
        assert_eq!(strings(&out), ["--root", "policy", "state", "get"]);
        assert_eq!(dir, None);
    }
}
