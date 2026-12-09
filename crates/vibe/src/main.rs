//! `vibe`: the v0.5 CLI front door.
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use vibe::cmd::doctor::find_on_path;
use vibe::cmd::{self, install};
use vibe::hookengine::Kind;
use vibe::paths::{Harness, Paths, Scope};
use vibe::store::{import, init};
use vibe_core::dirs::Env;
use vibe_core::exit;

/// One global store, projected into every agent harness.
#[derive(Parser)]
#[command(
    name = "vibe",
    version,
    long_version = concat!(env!("CARGO_PKG_VERSION"), " (revision ", env!("VIBE_SOURCE_REVISION"), ")"),
    about = "Manage agent configuration and project specifications.",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Global store: skills, MCPs, instructions.
    #[command(arg_required_else_help = true)]
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Wire vibe into your agents.
    Install {
        #[command(flatten)]
        hosts: HostArgs,
        #[command(flatten)]
        scope: ScopeArgs,
        /// Claude Code on the web only; other cloud agents (e.g. Codex cloud, Factory/Droid cloud)
        /// are not supported yet. Wires Claude at user scope and writes nothing in the repository.
        #[arg(long = "claude-cloud", conflicts_with_all = ["global", "local"])]
        cloud: bool,
        /// The old spelling of `--claude-cloud`; only prints the rename hint.
        #[arg(long = "cloud", hide = true)]
        old_cloud: bool,
        /// Directory holding vibe's own skills.
        #[arg(long, value_name = "DIR")]
        toolkit: Option<PathBuf>,
        /// Install this plugin from the official marketplace; repeatable.
        #[arg(long = "plugin", value_name = "ID", conflicts_with = "no_plugins")]
        plugin: Vec<String>,
        /// Install no plugins from the official marketplace.
        #[arg(long)]
        no_plugins: bool,
        /// Plan only these tooling-manifest items; comma separated, repeatable.
        /// Ids: vibe-spec, vibe-flow, superpowers, feature-dev, bash, jq, git.
        #[arg(long, value_name = "ID", value_delimiter = ',')]
        only: Vec<String>,
        /// Where to write: `repo` (this repo), `user` or `global` (this machine's store).
        #[arg(long = "scope", value_name = "SCOPE", conflicts_with_all = ["global", "local", "cloud"])]
        where_to: Option<String>,
        /// Accept the defaults without asking.
        #[arg(long)]
        yes: bool,
        /// Show the plan without writing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove everything vibe created.
    Uninstall {
        #[command(flatten)]
        hosts: HostArgs,
        #[command(flatten)]
        scope: ScopeArgs,
        /// Show the plan without writing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Check every host, say what to fix.
    Doctor {
        #[command(flatten)]
        hosts: HostArgs,
        #[command(flatten)]
        scope: ScopeArgs,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Run a harness hook.
    Hook {
        #[command(subcommand)]
        event: HookEvent,
    },
    /// Project memory in docs/spec/.
    Spec {
        /// Arguments passed to the spec tool.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// One worktree per feature.
    Task {
        #[command(subcommand)]
        action: TaskAction,
    },
    /// Phases and gates for a feature.
    Flow {
        /// Arguments passed to the flow tool.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Run the independent review (forwards to `vibe-flow review`).
    Review,
}

#[derive(Subcommand)]
enum ConfigAction {
    /// Create the store.
    Init {
        /// Seed the root instructions from this file.
        #[arg(long, value_name = "FILE")]
        instructions: Option<PathBuf>,
    },
    /// Import an MCP list into the store.
    ImportMcp {
        /// The file to import.
        file: PathBuf,
        /// Keep literal secrets instead of placeholders.
        #[arg(long)]
        keep_literals: bool,
    },
    /// Show the store's state.
    Status {
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Project the store into every harness.
    Sync {
        /// Harnesses to sync, comma separated.
        #[arg(long, value_delimiter = ',')]
        harness: Vec<String>,
        /// Show the plan without writing.
        #[arg(long)]
        dry_run: bool,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
}

/// The host selection flags shared by `install`, `uninstall` and `doctor`.
#[derive(Args, Default)]
struct HostArgs {
    /// Claude Code.
    #[arg(long)]
    claude: bool,
    /// Codex CLI.
    #[arg(long)]
    codex: bool,
    /// Factory Droid.
    #[arg(long)]
    droid: bool,
    /// OpenCode.
    #[arg(long)]
    opencode: bool,
    /// Hermes Agent.
    #[arg(long)]
    hermes: bool,
    /// OMP (oh-my-pi).
    #[arg(long)]
    omp: bool,
    /// Every host; without a host flag, only the detected ones.
    #[arg(
        long,
        conflicts_with_all = ["claude", "codex", "droid", "opencode", "hermes", "omp", "harness"]
    )]
    all: bool,
    /// Alias for the host flags: ids, comma separated.
    #[arg(long, value_delimiter = ',', hide = true)]
    harness: Vec<String>,
}

impl HostArgs {
    /// The hosts the flags name, in flag order; empty when none was named.
    fn named(&self) -> Result<Vec<Harness>, String> {
        let mut hosts = parse_harnesses(&self.harness)?.unwrap_or_default();
        let flags = [
            (self.claude, Harness::Claude),
            (self.codex, Harness::Codex),
            (self.droid, Harness::Droid),
            (self.opencode, Harness::Opencode),
            (self.hermes, Harness::Hermes),
            (self.omp, Harness::Omp),
        ];
        hosts.extend(flags.into_iter().filter(|(on, _)| *on).map(|(_, h)| h));
        Ok(hosts)
    }
}

/// The scope flags shared by `install`, `uninstall` and `doctor`.
#[derive(Args, Default)]
struct ScopeArgs {
    /// Act on the user's own configuration (the default).
    #[arg(long, conflicts_with = "local")]
    global: bool,
    /// Act on one repository; DIR defaults to the git root of the current directory.
    #[arg(long, value_name = "DIR", num_args = 0..=1)]
    local: Option<Option<PathBuf>>,
}

impl ScopeArgs {
    fn resolve(&self) -> Result<Scope, String> {
        let cwd = std::env::current_dir().map_err(|e| format!("current directory: {e}"))?;
        install::resolve_scope(self.local.as_ref().map(|d| d.as_deref()), &cwd)
    }
}

#[derive(Subcommand)]
enum TaskAction {
    /// Create a task workspace, or complete or extend an existing one.
    Start {
        /// The workspace id: lowercase letters, digits and '-'.
        id: String,
        /// A registered repository (project name or id); repeatable, the first is primary.
        #[arg(long)]
        repo: Vec<String>,
        /// The ref each new worktree branch is cut from.
        #[arg(long, value_name = "BASE")]
        from: Option<String>,
        /// The branch every repository uses; defaults to `task/<id>`.
        #[arg(long, value_name = "BRANCH")]
        branch: Option<String>,
        /// The task brief.
        #[arg(long, conflicts_with = "brief_file")]
        brief: Option<String>,
        /// Read the task brief from a file.
        #[arg(long, value_name = "FILE")]
        brief_file: Option<PathBuf>,
    },
    /// List task workspaces.
    List {
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show task workspace status.
    Status {
        /// The workspace id.
        id: Option<String>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Remove a task workspace; refuses mid-flow, names unsaved files first.
    Remove {
        /// The workspace id.
        id: String,
    },
    /// Move uncommitted spec files into the main checkout, then remove.
    Archive {
        /// The workspace id.
        id: String,
    },
}

enum StoreAction {
    Init { instructions: Option<PathBuf> },
    ImportMcp { file: PathBuf, keep_literals: bool },
    Status { json: bool },
}

/// The host a hook event comes from.
fn host_id(id: &str) -> Result<Harness, String> {
    Harness::parse(id).ok_or_else(|| {
        let known: Vec<&str> = Harness::ALL.iter().map(|h| h.id()).collect();
        format!(
            "unknown host `{id}` (expected one of: {})",
            known.join(", ")
        )
    })
}

#[derive(Subcommand)]
enum HookEvent {
    /// Print the spec skill embedded in the running hook binary.
    PrintSpecSkill,
    /// Re-project the store and add the session context at session start.
    SessionStart {
        /// The harness that started the session (legacy: the notice only).
        #[arg(long, conflicts_with = "host")]
        harness: Option<String>,
        /// The host that started the session: the full engine for that host.
        #[arg(long, value_parser = host_id)]
        host: Option<Harness>,
    },
    /// A prompt was submitted.
    Prompt {
        /// The host that raised the event.
        #[arg(long, value_parser = host_id)]
        host: Harness,
    },
    /// A tool is about to run.
    PreTool {
        /// The host that raised the event.
        #[arg(long, value_parser = host_id)]
        host: Harness,
    },
    /// A tool ran.
    PostTool {
        /// The host that raised the event.
        #[arg(long, value_parser = host_id)]
        host: Harness,
    },
    /// The agent finished its turn.
    Stop {
        /// The host that raised the event.
        #[arg(long, value_parser = host_id)]
        host: Harness,
    },
}

/// Runs a hook event. `SessionStart` without `--host` keeps the legacy notice-only path.
fn hook_command(event: HookEvent) -> ExitCode {
    let (host, kind) = match event {
        HookEvent::PrintSpecSkill => {
            return match vibe::payload::embedded_spec_skill() {
                Some(skill) if io::stdout().write_all(skill.as_bytes()).is_ok() => {
                    ExitCode::SUCCESS
                }
                _ => ExitCode::FAILURE,
            };
        }
        HookEvent::SessionStart {
            host: None,
            harness,
        } => {
            return code(cmd::hook::run_from_env(
                harness.as_deref().and_then(Harness::parse),
                &mut io::stdout(),
                &mut io::stderr(),
            ));
        }
        HookEvent::SessionStart {
            host: Some(host), ..
        } => (host, Kind::SessionStart),
        HookEvent::Prompt { host } => (host, Kind::Prompt),
        HookEvent::PreTool { host } => (host, Kind::PreTool),
        HookEvent::PostTool { host } => (host, Kind::PostTool),
        HookEvent::Stop { host } => (host, Kind::Stop),
    };
    code(cmd::hook::run_engine(
        host,
        kind,
        &mut io::stdin(),
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn refuse(msg: &str) -> ExitCode {
    eprintln!("vibe: {msg}");
    ExitCode::from(exit::FINDINGS)
}

fn store_command(action: StoreAction) -> ExitCode {
    let paths = match Paths::from_env(&Env::from_process()) {
        Ok(p) => p,
        Err(e) => return refuse(&e.to_string()),
    };
    match action {
        StoreAction::Init { instructions } => match init::init(&paths, instructions.as_deref()) {
            Ok(report) => {
                for e in report.entries {
                    let word = if e.created { "created" } else { "exists" };
                    println!("{word} {}", e.path.display());
                }
                ExitCode::SUCCESS
            }
            Err(e) => refuse(&e),
        },
        StoreAction::ImportMcp {
            file,
            keep_literals,
        } => match import::import(&file, &paths, keep_literals) {
            Ok(report) => {
                for name in &report.added {
                    println!("added {name}");
                }
                for name in &report.kept_existing {
                    println!("kept {name} (already in store)");
                }
                for var in &report.vars {
                    println!("export {var}");
                }
                for w in &report.warnings {
                    eprintln!("warning: {w}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => refuse(&e),
        },
        StoreAction::Status { json } => code(cmd::status::status(
            &paths,
            json,
            &mut io::stdout(),
            &mut io::stderr(),
        )),
    }
}

fn code(c: u8) -> ExitCode {
    ExitCode::from(c)
}

fn parse_harnesses(ids: &[String]) -> Result<Option<Vec<Harness>>, String> {
    if ids.is_empty() {
        return Ok(None);
    }
    ids.iter()
        .map(|id| Harness::parse(id).ok_or_else(|| format!("unknown harness `{id}`")))
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn usage(msg: &str) -> ExitCode {
    eprintln!("vibe: {msg}");
    ExitCode::from(exit::USAGE)
}

fn sync_command(harness: &[String], dry_run: bool, json: bool) -> ExitCode {
    let harnesses = match parse_harnesses(harness) {
        Ok(h) => h,
        Err(e) => return usage(&e),
    };
    let paths = match Paths::from_env(&Env::from_process()) {
        Ok(p) => p,
        Err(e) => return refuse(&e.to_string()),
    };
    code(cmd::sync::sync(
        &paths,
        harnesses,
        dry_run,
        json,
        "claude",
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

/// `--only` ids resolved against the tooling manifest; an unknown id is a usage error naming
/// the known ones. The order is the command line's, without duplicates.
fn only_ids(ids: &[String]) -> Result<Option<Vec<&'static str>>, String> {
    if ids.is_empty() {
        return Ok(None);
    }
    let mut out: Vec<&'static str> = Vec::new();
    for id in ids {
        let Some(it) = vibe::tooling::item(id) else {
            let known: Vec<&str> = vibe::tooling::ITEMS.iter().map(|i| i.id).collect();
            return Err(format!(
                "unknown --only item `{id}` (expected one of: {})",
                known.join(", ")
            ));
        };
        if !out.contains(&it.id) {
            out.push(it.id);
        }
    }
    Ok(Some(out))
}

// One parameter per install flag, in the order the `Install` command declares them.
#[allow(clippy::too_many_arguments)]
fn install_command(
    hosts: &HostArgs,
    scope: &ScopeArgs,
    cloud: bool,
    old_cloud: bool,
    toolkit: Option<PathBuf>,
    plugins: (Vec<String>, bool),
    only: &[String],
    scope_name: Option<&str>,
    yes: bool,
    dry_run: bool,
) -> ExitCode {
    if old_cloud {
        return usage(
            "--cloud was renamed to --claude-cloud; only Claude Code on the web is supported",
        );
    }
    let only = match only_ids(only) {
        Ok(o) => o,
        Err(e) => return usage(&e),
    };
    let mut named = match hosts.named() {
        Ok(h) => h,
        Err(e) => return usage(&e),
    };
    if cloud {
        if hosts.all || named.iter().any(|h| *h != Harness::Claude) {
            return usage(
                "--claude-cloud wires Claude Code on the web only; other cloud clients are not supported yet",
            );
        }
        named = vec![Harness::Claude];
    }
    let cwd = match std::env::current_dir() {
        Ok(d) => d,
        Err(e) => return usage(&format!("current directory: {e}")),
    };
    let scope_explicit = scope.global || scope.local.is_some();
    let mut scope = match scope_name {
        Some(name) => match install::resolve_scope_named(name, &cwd) {
            Ok(s) => s,
            Err(e) => return usage(&e),
        },
        None => match scope.resolve() {
            Ok(s) => s,
            Err(e) => return usage(&e),
        },
    };
    let env = Env::from_process();
    let paths = match Paths::from_env(&env) {
        Ok(p) => p,
        Err(e) => return refuse(&e.to_string()),
    };
    let sel = install::resolve_hosts(&paths, &named, hosts.all, &|name| {
        find_on_path(name, env.var("PATH")).is_some()
    });
    let interactive = install::asks(yes, cloud);
    let mut harnesses = (!named.is_empty() || hosts.all).then_some(sel.hosts.clone());
    let explicit = sel.explicit;
    let mut interactive_eligible = Vec::new();
    if interactive {
        let store = match vibe::store::load(&paths) {
            Ok(store) => store,
            Err(e) => return refuse(&e.to_string()),
        };
        let disabled_store: Vec<_> = sel
            .hosts
            .iter()
            .copied()
            .filter(|h| !store.config.enabled.get(h).copied().unwrap_or(true))
            .collect();
        let eligible: Vec<_> = sel
            .hosts
            .iter()
            .copied()
            .filter(|h| {
                !disabled_store.contains(h)
                    && install::host_eligible(*h, &|name| {
                        find_on_path(name, env.var("PATH")).is_some()
                    })
            })
            .collect();
        interactive_eligible = eligible.clone();
        let stdin = io::stdin();
        let mut input = stdin.lock();
        match install::ask_options(
            install::DialogOptions {
                detected: &sel.hosts,
                eligible: &eligible,
                disabled_store: &disabled_store,
                cwd: &cwd,
                initial_scope: scope.clone(),
                ask_hosts: harnesses.is_none(),
                ask_scope: scope_name.is_none() && !scope_explicit,
            },
            &mut input,
            &mut io::stdout(),
        ) {
            Ok(answers) => {
                if harnesses.is_some() || answers.hosts != sel.hosts {
                    harnesses = Some(answers.hosts);
                }
                scope = answers.scope;
            }
            Err(e) => return usage(&e),
        }
    }
    let (plugin, no_plugins) = plugins;
    let plugins = if no_plugins {
        cmd::install::SetChoice::Set(Vec::new())
    } else if plugin.is_empty() {
        cmd::install::SetChoice::Default
    } else {
        cmd::install::SetChoice::Set(plugin)
    };
    let opts = cmd::install::InstallOpts {
        harnesses,
        explicit,
        toolkit,
        plugins,
        only,
        yes,
        dry_run,
        scope,
        cloud,
        remote: env.var("CLAUDE_CODE_REMOTE") == Some("true"),
    };
    if interactive && !dry_run {
        let mut preview = opts.clone();
        preview.dry_run = true;
        if explicit {
            for host in &sel.hosts {
                if !interactive_eligible.contains(host) {
                    let _ = writeln!(
                        io::stdout(),
                        "host {} failed — unavailable or disabled",
                        host.id()
                    );
                }
            }
            preview.harnesses = Some(interactive_eligible.clone());
            preview.explicit = false;
        }
        let _ = writeln!(
            io::stdout(),
            "Selected agents: {}",
            opts.harnesses
                .as_deref()
                .unwrap_or(&sel.hosts)
                .iter()
                .map(|h| h.id())
                .collect::<Vec<_>>()
                .join(", ")
        );
        match &opts.scope {
            Scope::Global => {
                let _ = writeln!(
                    io::stdout(),
                    "Destination: user store {}",
                    paths.store_json().display()
                );
            }
            Scope::Local(dir) => {
                let _ = writeln!(
                    io::stdout(),
                    "Destination: {} (also user store and host marketplaces/settings)",
                    dir.display()
                );
            }
        }
        let preview_code = cmd::install::install(
            &paths,
            preview,
            "claude",
            &mut io::stdout(),
            &mut io::stderr(),
        );
        if preview_code != 0 {
            return code(preview_code);
        }
        let stdin = io::stdin();
        if !install::confirm(&mut stdin.lock(), &mut io::stdout()) {
            let _ = writeln!(io::stdout(), "Installation cancelled.");
            return ExitCode::SUCCESS;
        }
    }
    code(cmd::install::install(
        &paths,
        opts,
        "claude",
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

/// The hosts a command acts on: the named ones; empty means every host (nothing named, or `--all`).
fn selected_hosts(hosts: &HostArgs) -> Result<Vec<Harness>, String> {
    if hosts.all {
        return Ok(Vec::new());
    }
    hosts.named()
}

fn uninstall_command(hosts: &HostArgs, scope: &ScopeArgs, dry_run: bool) -> ExitCode {
    let hosts = match selected_hosts(hosts) {
        Ok(h) => h,
        Err(e) => return usage(&e),
    };
    let scope = match scope.resolve() {
        Ok(s) => s,
        Err(e) => return usage(&e),
    };
    let paths = match Paths::from_env(&Env::from_process()) {
        Ok(p) => p,
        Err(e) => return refuse(&e.to_string()),
    };
    if let Scope::Local(repo) = scope {
        if !repo.is_dir() {
            return usage(&format!("--local {}: not a directory", repo.display()));
        }
        return code(cmd::uninstall::uninstall_local(
            &paths,
            &repo,
            &hosts,
            dry_run,
            "claude",
            &mut io::stdout(),
            &mut io::stderr(),
        ));
    }
    code(cmd::uninstall::uninstall(
        &paths,
        &hosts,
        dry_run,
        "claude",
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn doctor_command(hosts: &HostArgs, scope: &ScopeArgs, json: bool) -> ExitCode {
    let hosts = match selected_hosts(hosts) {
        Ok(h) => h,
        Err(e) => return usage(&e),
    };
    let scope = match scope.resolve() {
        Ok(s) => s,
        Err(e) => return usage(&e),
    };
    let paths = match Paths::from_env(&Env::from_process()) {
        Ok(p) => p,
        Err(e) => return refuse(&e.to_string()),
    };
    let local = match &scope {
        Scope::Local(repo) if !repo.is_dir() => {
            return usage(&format!("--local {}: not a directory", repo.display()));
        }
        Scope::Local(repo) => Some(repo.as_path()),
        Scope::Global => None,
    };
    let opts = cmd::doctor::DoctorOpts {
        hosts: &hosts,
        local,
        json,
    };
    code(cmd::doctor::doctor(
        &paths,
        &opts,
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn config_command(action: ConfigAction) -> ExitCode {
    match action {
        ConfigAction::Init { instructions } => store_command(StoreAction::Init { instructions }),
        ConfigAction::ImportMcp {
            file,
            keep_literals,
        } => store_command(StoreAction::ImportMcp {
            file,
            keep_literals,
        }),
        ConfigAction::Status { json } => store_command(StoreAction::Status { json }),
        ConfigAction::Sync {
            harness,
            dry_run,
            json,
        } => sync_command(&harness, dry_run, json),
    }
}

fn main() -> ExitCode {
    // Preserve the complete spec and review tails, including help, `--` and OS strings.
    let argv: Vec<OsString> = std::env::args_os().collect();
    // `vibe review` runs `vibe-flow` as the gate that decides whether code passes, so a
    // binary of that name from anywhere else must be refused. Answer the identity probe
    // before any dispatch: it works under every name this binary is installed as.
    if argv.get(1).is_some_and(|arg| arg == vibe::MULTICALL_PROBE) {
        println!("{} {}", vibe::MULTICALL_MARKER, env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    // A copy or symlink named after a tool behaves exactly as that tool's own binary.
    match argv.first().and_then(|argv0| vibe::multicall(argv0)) {
        Some(vibe::Tool::Spec) => return code(vibe_spec::run_process(&argv)),
        Some(vibe::Tool::Flow) => return code(cmd::flow::run_argv(&argv)),
        None => {}
    }
    if argv.get(1).is_some_and(|arg| arg == "spec") {
        return code(cmd::spec::spec(&argv[2..]));
    }
    if argv.get(1).is_some_and(|arg| arg == "flow") {
        return code(cmd::flow::flow(&argv[2..]));
    }
    if argv.get(1).is_some_and(|arg| arg == "review") {
        return code(cmd::review::review(&argv[2..]));
    }
    if argv.len() == 1 {
        eprint!(
            "{}",
            vibe::ui::help(&vibe::ui::style::Style::stderr(), env!("CARGO_PKG_VERSION"))
        );
        return ExitCode::from(exit::USAGE);
    }
    if argv.len() == 2 && (argv[1] == "--help" || argv[1] == "-h") {
        print!(
            "{}",
            vibe::ui::help(&vibe::ui::style::Style::stdout(), env!("CARGO_PKG_VERSION"))
        );
        return ExitCode::SUCCESS;
    }
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        // Exit 2 is a block to a host: a mistyped hook command must never deny a tool call.
        Err(e) if e.use_stderr() && argv.get(1).is_some_and(|arg| arg == "hook") => {
            let _ = e.print();
            return ExitCode::from(exit::FINDINGS);
        }
        Err(e) => e.exit(),
    };
    match cli.command {
        Command::Config { action } => config_command(action),
        Command::Hook { event } => hook_command(event),
        Command::Install {
            hosts,
            scope,
            cloud,
            old_cloud,
            toolkit,
            plugin,
            no_plugins,
            only,
            where_to,
            yes,
            dry_run,
        } => install_command(
            &hosts,
            &scope,
            cloud,
            old_cloud,
            toolkit,
            (plugin, no_plugins),
            &only,
            where_to.as_deref(),
            yes,
            dry_run,
        ),
        Command::Uninstall {
            hosts,
            scope,
            dry_run,
        } => uninstall_command(&hosts, &scope, dry_run),
        Command::Doctor { hosts, scope, json } => doctor_command(&hosts, &scope, json),
        Command::Spec { args } => {
            let args: Vec<OsString> = args.into_iter().map(OsString::from).collect();
            code(cmd::spec::spec(&args))
        }
        Command::Task { action } => code(cmd::task::task(
            match action {
                TaskAction::Start {
                    id,
                    repo,
                    from,
                    branch,
                    brief,
                    brief_file,
                } => cmd::task::TaskCommand::Start(cmd::task::StartArgs {
                    id,
                    repos: repo,
                    from,
                    branch,
                    brief,
                    brief_file,
                }),
                TaskAction::List { json } => cmd::task::TaskCommand::List { json },
                TaskAction::Status { id, json } => cmd::task::TaskCommand::Status { id, json },
                TaskAction::Remove { id } => cmd::task::TaskCommand::Remove { id },
                TaskAction::Archive { id } => cmd::task::TaskCommand::Archive { id },
            },
            &mut io::stdout(),
            &mut io::stderr(),
        )),
        Command::Flow { args } => {
            let args: Vec<OsString> = args.into_iter().map(OsString::from).collect();
            code(cmd::flow::flow(&args))
        }
        Command::Review => code(cmd::review::review(&[])),
    }
}
