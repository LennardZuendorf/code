//! Host profiles: one per id in `flow/reference/host-surfaces.json`.
//!
//! A profile claims a capability only when a documented flag provides it.
//! Anything unverified stays unclaimed, and a profile missing a required
//! capability makes the run `could_not_run` naming it, before any process
//! starts.
use super::spawn::{Answer, SpawnError, SpawnRequest, spawn};
use crate::paths::Env;
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    /// Read-only tools only.
    ToolRestriction,
    /// One machine-readable answer on stdout.
    StructuredAnswer,
    TurnLimit,
    /// Does not load AGENTS.md, CLAUDE.md or skills from the working directory.
    NoAutoloadedInstructions,
}

/// Every capability a host must enforce, in the order a gap is reported.
pub const REQUIRED: [Capability; 4] = [
    Capability::ToolRestriction,
    Capability::StructuredAnswer,
    Capability::TurnLimit,
    Capability::NoAutoloadedInstructions,
];

impl Capability {
    pub fn name(self) -> &'static str {
        match self {
            Self::ToolRestriction => "tool restriction",
            Self::StructuredAnswer => "structured answer",
            Self::TurnLimit => "turn limit",
            Self::NoAutoloadedInstructions => "no auto-loaded instructions",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Json,
    Text,
}

/// How a host receives the prompt. Argv is bounded by ARG_MAX (E2BIG), so a
/// host that reads stdin must use `Stdin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptVia {
    Arg,
    Stdin,
}

pub struct ArgvRequest<'a> {
    pub prompt: &'a str,
    /// A model name or tier alias; `None` keeps the host default.
    pub model: Option<&'a str>,
    pub turns: u64,
    pub format: OutputFormat,
}

#[derive(Debug)]
pub struct Profile {
    pub id: &'static str,
    pub binary: &'static str,
    pub capabilities: &'static [Capability],
    /// Environment variables set inside a session of this host.
    pub markers: &'static [&'static str],
    /// Credentials passed through to the child.
    pub auth_env: &'static [&'static str],
    pub verified_against: &'static str,
    pub prompt_via: PromptVia,
    pub argv: fn(&ArgvRequest<'_>) -> Vec<String>,
}

fn claude_argv(r: &ArgvRequest<'_>) -> Vec<String> {
    let format = match r.format {
        OutputFormat::Json => "json",
        OutputFormat::Text => "text",
    };
    let mut a: Vec<String> = [
        "-p",
        "--output-format",
        format,
        "--max-turns",
        &r.turns.to_string(),
        "--tools=Read,Grep,Glob",
        "--permission-mode",
        "dontAsk",
        "--safe-mode",
        "--disable-slash-commands",
        "--strict-mcp-config",
        "--no-session-persistence",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    if let Some(m) = r.model {
        a.push("--model".into());
        a.push(m.into());
    }
    a
}

fn opencode_argv(r: &ArgvRequest<'_>) -> Vec<String> {
    vec!["run".into(), r.prompt.into()]
}

fn exec_argv(r: &ArgvRequest<'_>) -> Vec<String> {
    vec!["exec".into(), r.prompt.into()]
}

static PROFILES: [Profile; 4] = [
    Profile {
        id: "claude",
        binary: "claude",
        // Pinned against `claude --help` of 2.1.336: -p/--print and
        // --output-format json (StructuredAnswer), --tools (ToolRestriction),
        // --safe-mode (NoAutoloadedInstructions: CLAUDE.md, skills, plugins,
        // hooks off). --max-turns is accepted and enforced (error_max_turns
        // observed) but is absent from --help: TurnLimit rests on that
        // observation, not a listed flag. With no prompt argument `-p` reads
        // the prompt from stdin (probed live), so no brief rides on argv.
        capabilities: &REQUIRED,
        markers: &["CLAUDECODE"],
        auth_env: &[
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
            "CLAUDE_CODE_OAUTH_TOKEN",
        ],
        verified_against: "claude 2.1.336 `claude --help` (--max-turns unlisted, probed live); https://docs.claude.com/en/docs/claude-code/plugins",
        prompt_via: PromptVia::Stdin,
        argv: claude_argv,
    },
    Profile {
        id: "opencode",
        binary: "opencode",
        capabilities: &[],
        markers: &[],
        auth_env: &[],
        verified_against: "unverified: https://opencode.ai/docs/cli/ documents `opencode run` with no flags",
        prompt_via: PromptVia::Arg,
        argv: opencode_argv,
    },
    Profile {
        id: "codex",
        binary: "codex",
        capabilities: &[],
        markers: &[],
        auth_env: &["OPENAI_API_KEY"],
        verified_against: "unverified: https://developers.openai.com/codex/skills (headless flags not confirmed)",
        prompt_via: PromptVia::Arg,
        argv: exec_argv,
    },
    Profile {
        id: "droid",
        binary: "droid",
        capabilities: &[],
        markers: &[],
        auth_env: &["FACTORY_API_KEY"],
        verified_against: "unverified: https://docs.factory.ai/cli/configuration/plugins (headless flags not confirmed)",
        prompt_via: PromptVia::Arg,
        argv: exec_argv,
    },
];

pub fn profiles() -> &'static [Profile] {
    &PROFILES
}

pub fn ids() -> Vec<&'static str> {
    PROFILES.iter().map(|p| p.id).collect()
}

/// A usage error: the caller named an unknown host, or none could be inferred.
#[derive(Debug, PartialEq, Eq)]
pub enum ResolveError {
    Unknown {
        given: String,
        ids: Vec<&'static str>,
    },
    Undetermined {
        ids: Vec<&'static str>,
    },
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown { given, ids } => {
                write!(f, "unknown host '{given}'; hosts: {}", ids.join(", "))
            }
            Self::Undetermined { ids } => write!(
                f,
                "no host given and none inferred; pass --host <{}>",
                ids.join("|")
            ),
        }
    }
}

impl std::error::Error for ResolveError {}

/// `--host` wins; otherwise the first profile whose marker is set.
pub fn resolve(flag: Option<&str>, env: &dyn Env) -> Result<&'static Profile, ResolveError> {
    if let Some(id) = flag {
        return PROFILES
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| ResolveError::Unknown {
                given: id.to_string(),
                ids: ids(),
            });
    }
    PROFILES
        .iter()
        .find(|p| p.markers.iter().any(|m| env.get(m).is_some()))
        .ok_or(ResolveError::Undetermined { ids: ids() })
}

/// `Err` names the first required capability the profile does not claim.
pub fn check_capabilities(profile: &Profile) -> Result<(), String> {
    for cap in REQUIRED {
        if !profile.capabilities.contains(&cap) {
            return Err(format!(
                "host '{}' cannot enforce {}",
                profile.id,
                cap.name()
            ));
        }
    }
    Ok(())
}

pub struct HostRun<'a> {
    pub prompt: &'a str,
    pub model: Option<&'a str>,
    pub turns: u64,
    pub cwd: &'a Path,
    pub deadline: Duration,
    pub parent_env: Vec<(String, String)>,
}

#[derive(Debug)]
pub enum RunError {
    /// A capability gap: the run is `could_not_run` and no process started.
    CouldNotRun(String),
    Spawn(SpawnError),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CouldNotRun(m) => write!(f, "{m}"),
            Self::Spawn(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for RunError {}

/// Check the capabilities, then spawn the host headless. Fails closed.
pub fn run_host(profile: &Profile, run: &HostRun<'_>) -> Result<Answer, RunError> {
    check_capabilities(profile).map_err(RunError::CouldNotRun)?;
    let args = (profile.argv)(&ArgvRequest {
        prompt: run.prompt,
        model: run.model,
        turns: run.turns,
        format: OutputFormat::Json,
    });
    spawn(&SpawnRequest {
        program: profile.binary.to_string(),
        args,
        cwd: run.cwd.to_path_buf(),
        deadline: run.deadline,
        parent_env: run.parent_env.clone(),
        auth_env: profile.auth_env.iter().map(|s| (*s).to_string()).collect(),
        stdin_text: (profile.prompt_via == PromptVia::Stdin).then(|| run.prompt.to_string()),
    })
    .map_err(RunError::Spawn)
}
