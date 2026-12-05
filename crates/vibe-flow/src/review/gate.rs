//! The gate: a review passes only when it is current, complete and clean.
use super::finding::{Finding, FindingVerdict, Severity, StageId};
use super::{EXIT_BLOCKING, EXIT_CLEAN, EXIT_INCOMPLETE};
use serde_json::{Value, json};

/// The one reason S-3 may be skipped.
pub const REASON_ONE_WORKTREE: &str = "one worktree";
/// The reason S-1 may be skipped, and only when the settings allow it.
pub const REASON_NO_REQUIREMENTS: &str = "no requirements";
/// The reason S-1 is skipped when the review has no feature at all.
pub const REASON_NO_FEATURE: &str = "no feature";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ran,
    CouldNotRun(String),
    Skipped(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stage {
    pub id: StageId,
    pub outcome: Outcome,
}

impl Stage {
    pub fn to_value(&self) -> Value {
        let (outcome, reason) = match &self.outcome {
            Outcome::Ran => ("ran", None),
            Outcome::CouldNotRun(r) => ("could_not_run", Some(r)),
            Outcome::Skipped(r) => ("skipped", Some(r)),
        };
        let mut v = json!({ "id": self.id.as_str(), "outcome": outcome });
        if let (Some(r), Some(m)) = (reason, v.as_object_mut()) {
            m.insert("reason".into(), json!(r));
        }
        v
    }

    pub fn from_value(v: &Value) -> Result<Self, String> {
        let id = v
            .get("id")
            .and_then(Value::as_str)
            .and_then(StageId::parse)
            .ok_or("stage id is not S-1, S-2 or S-3")?;
        let reason = || {
            v.get("reason")
                .and_then(Value::as_str)
                .filter(|r| !r.trim().is_empty())
                .map(str::to_string)
                .ok_or_else(|| format!("{} needs a reason", id.as_str()))
        };
        let outcome = match v.get("outcome").and_then(Value::as_str) {
            Some("ran") => Outcome::Ran,
            Some("could_not_run") => Outcome::CouldNotRun(reason()?),
            Some("skipped") => Outcome::Skipped(reason()?),
            _ => return Err("stage outcome is not ran, could_not_run or skipped".into()),
        };
        Ok(Self { id, outcome })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Passed,
    GapsFound,
    HumanNeeded,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::GapsFound => "gaps_found",
            Self::HumanNeeded => "human_needed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Passed, Self::GapsFound, Self::HumanNeeded]
            .into_iter()
            .find(|v| v.as_str() == s)
    }
}

/// What a run observed. There is no verdict field: callers cannot supply one.
pub struct Facts<'a> {
    /// The candidate digest the review ran against.
    pub reviewed: &'a str,
    /// The candidate digest now.
    pub live: &'a str,
    pub stages: &'a [Stage],
    pub findings: &'a [Finding],
    /// The tiers that block, from the settings.
    pub blocking: &'a [Severity],
    pub allow_skip_without_requirements: bool,
    /// A requirement remains that only a human can settle.
    pub human_checks: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Derived {
    pub verdict: Verdict,
    pub reason: Option<String>,
}

fn human(reason: impl Into<String>) -> Derived {
    Derived {
        verdict: Verdict::HumanNeeded,
        reason: Some(reason.into()),
    }
}

fn skip_allowed(id: StageId, reason: &str, allow_no_requirements: bool) -> bool {
    match id {
        StageId::S3 => reason == REASON_ONE_WORKTREE,
        StageId::S1 => {
            reason == REASON_NO_FEATURE
                || (allow_no_requirements && reason == REASON_NO_REQUIREMENTS)
        }
        StageId::S2 => false,
    }
}

fn incomplete(f: &Facts) -> Option<String> {
    if f.stages.is_empty() {
        return Some("no stage reported".into());
    }
    for stage in f.stages {
        match &stage.outcome {
            Outcome::Ran => {}
            Outcome::CouldNotRun(r) => {
                return Some(format!("{} could not run: {r}", stage.id.as_str()));
            }
            Outcome::Skipped(r) if skip_allowed(stage.id, r, f.allow_skip_without_requirements) => {
            }
            Outcome::Skipped(r) => {
                return Some(format!(
                    "{} was skipped for a reason that is not allowed: {r}",
                    stage.id.as_str()
                ));
            }
        }
    }
    for id in StageId::ALL {
        if !f.stages.iter().any(|s| s.id == id) {
            return Some(format!("{} did not report", id.as_str()));
        }
    }
    if f.findings
        .iter()
        .any(|x| x.verdict == FindingVerdict::Pending)
    {
        return Some("unverified findings remain".into());
    }
    None
}

/// Derive the verdict. Stale beats blocking, and blocking beats incomplete:
/// findings on old code are not actionable, but real findings stay actionable
/// when a later stage could not run.
pub fn derive(f: &Facts) -> Derived {
    if f.reviewed != f.live {
        return human("stale: the candidate changed after the review");
    }
    let blocks = f.findings.iter().any(|x| {
        x.verdict == FindingVerdict::Confirmed
            && f.blocking.contains(&x.severity)
            && !x.pre_existing
            && !x.acknowledged
    });
    if blocks {
        return Derived {
            verdict: Verdict::GapsFound,
            reason: None,
        };
    }
    if let Some(why) = incomplete(f) {
        return human(why);
    }
    if f.human_checks {
        return human("a requirement needs a human check");
    }
    Derived {
        verdict: Verdict::Passed,
        reason: None,
    }
}

pub fn exit_status(v: Verdict) -> u8 {
    match v {
        Verdict::Passed => EXIT_CLEAN,
        Verdict::GapsFound => EXIT_BLOCKING,
        Verdict::HumanNeeded => EXIT_INCOMPLETE,
    }
}
