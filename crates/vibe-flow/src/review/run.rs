//! One review run, start to close: settings at the branch point, the candidate
//! snapshot, the host, the run store, the stages, the verifiers, the verdict.
//!
//! The run never touches the flow cursor or the source tree. It reads the
//! candidate, writes under the run store, and closes through
//! [`report::close`], which takes the verdict only from [`gate::derive`].
use super::brief;
use super::finding::{Finding, id_ok};
use super::gate::{self, Facts, Stage};
use super::host;
use super::report::{self, EvidenceTarget};
use super::settings::{self, Loaded, git};
use super::stage::{self, Raised, Requirements, Shared, Worktree};
use super::store::{NewRun, RunState, Store};
use super::verify;
use crate::candidate;
use crate::paths::{Env, FlowPaths};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use vibe_core::dirs::Env as VibeEnv;

pub struct Context<'a> {
    pub paths: &'a FlowPaths,
    /// Environment lookups for host inference (`CLAUDECODE`).
    pub env: &'a dyn Env,
    /// The parent environment handed to the spawner, which scrubs it.
    pub vars: Vec<(String, String)>,
}

pub struct Options<'a> {
    pub host: Option<&'a str>,
    pub base: Option<&'a str>,
    /// Worktree roots to review; empty means the project root.
    pub worktrees: &'a [PathBuf],
    pub feature: Option<&'a str>,
    pub record: Option<&'a EvidenceTarget>,
    /// The caller passed `--continue`: the run does not count as automatic.
    pub explicit: bool,
}

#[derive(Debug)]
pub enum RunError {
    /// The caller asked for something the command cannot do: exit 2.
    Usage(String),
    /// The run cap stopped the request: exit 3.
    Stopped(String),
    /// The engine could not finish: exit 3.
    Failed(String),
}

impl RunError {
    pub fn message(&self) -> &str {
        match self {
            Self::Usage(m) | Self::Stopped(m) | Self::Failed(m) => m,
        }
    }
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())
    }
}

impl std::error::Error for RunError {}

/// What a request ended with: a run it closed, or an existing run it returned.
#[derive(Debug)]
pub struct Executed {
    pub run_id: String,
    /// The request returned a run for an unchanged candidate; no agent started.
    pub existing: bool,
    /// `done`, or `running` when an existing run is still open after the wait.
    pub state: String,
    pub verdict: Option<gate::Verdict>,
    pub reason: Option<String>,
    /// The report path relative to the project root.
    pub report: Option<String>,
    /// `latest.json` for a closed run, the status document for an open one.
    pub result: Value,
    pub exit: u8,
}

fn failed<T>(e: impl std::fmt::Display) -> Result<T, RunError> {
    Err(RunError::Failed(e.to_string()))
}

fn candidate_of(roots: &[PathBuf]) -> Result<String, String> {
    let first = roots.first().ok_or("no worktree to review")?;
    if roots.len() == 1 {
        return candidate::snapshot(first);
    }
    let mut bytes = Vec::new();
    for r in roots {
        let snap = candidate::snapshot(r)?;
        bytes.extend_from_slice(&(snap.len() as u64).to_be_bytes());
        bytes.extend_from_slice(snap.as_bytes());
    }
    candidate::digest(first, &bytes)
}

fn default_base(root: &Path) -> Option<String> {
    ["origin/main", "main", "origin/master", "master"]
        .into_iter()
        .find(|c| {
            git(
                root,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("{c}^{{commit}}"),
                ],
            )
            .is_ok()
        })
        .map(str::to_string)
}

fn load_settings(venv: &VibeEnv, root: &Path, base: &str) -> Result<Loaded, RunError> {
    settings::load(venv, root, base).map_err(|e| {
        if e.starts_with("no branch point") || e.contains("not a usable base") {
            RunError::Usage(e)
        } else {
            RunError::Failed(e)
        }
    })
}

fn prepare(roots: &[PathBuf], base: &str, loaded: &Loaded) -> Result<Vec<Worktree>, RunError> {
    let labels = stage::labels(roots);
    let mut out = Vec::new();
    for (i, root) in roots.iter().enumerate() {
        let bp = if i == 0 {
            loaded.branch_point.clone()
        } else {
            settings::branch_point(root, base).map_err(RunError::Usage)?
        };
        let mut changed = brief::changed_files(root, &bp).map_err(RunError::Failed)?;
        changed.retain(|p| !brief::engine_output(p));
        let instructions = brief::collect_instructions(root, &bp, &changed, &loaded.settings)
            .map_err(RunError::Failed)?;
        let sensitive = brief::sensitive_changes(&changed, &loaded.settings);
        let prefix = if roots.len() > 1 {
            format!("{}/", labels[i])
        } else {
            String::new()
        };
        let diff = brief::change_diff(root, &bp, &prefix).map_err(RunError::Failed)?;
        let plain_diff = if prefix.is_empty() {
            diff.clone()
        } else {
            brief::change_diff(root, &bp, "").map_err(RunError::Failed)?
        };
        out.push(Worktree {
            root: root.clone(),
            label: labels[i].clone(),
            commits: stage::commit_messages(root, &bp),
            branch_point: bp,
            changed,
            instructions,
            sensitive,
            diff,
            plain_diff,
        });
    }
    Ok(out)
}

fn existing(
    cx: &Context,
    store: &Store,
    id: &str,
    record: Option<&EvidenceTarget>,
) -> Result<Executed, RunError> {
    let st = match store.fetch(id, Duration::from_secs(120)) {
        Ok(st) => st,
        Err(e) => return failed(e),
    };
    let dir = cx.paths.reviews_dir().join(id);
    if st["state"] != "done" {
        return Ok(Executed {
            run_id: id.to_string(),
            existing: true,
            state: st["state"].as_str().unwrap_or("running").to_string(),
            verdict: None,
            reason: st["reason"].as_str().map(str::to_string),
            report: None,
            result: st,
            exit: crate::review::EXIT_INCOMPLETE,
        });
    }
    if let Some(target) = record {
        report::record_existing(cx.paths, &dir, target).map_err(RunError::Failed)?;
    }
    let text = match std::fs::read_to_string(dir.join("latest.json")) {
        Ok(t) => t,
        Err(e) => return failed(format!("{}: {e}", dir.join("latest.json").display())),
    };
    let result: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => return failed(format!("{}: {e}", dir.join("latest.json").display())),
    };
    let verdict = result["verdict"].as_str().and_then(gate::Verdict::parse);
    let Some(v) = verdict else {
        return failed(format!("{id}: latest.json has no verdict"));
    };
    Ok(Executed {
        run_id: id.to_string(),
        existing: true,
        state: "done".into(),
        verdict: Some(v),
        reason: result["reason"].as_str().map(str::to_string),
        report: st["report"].as_str().map(str::to_string),
        result,
        exit: gate::exit_status(v),
    })
}

fn raised_findings(raised: &[Raised]) -> Vec<Finding> {
    raised.iter().map(|r| r.finding.clone()).collect()
}

/// Run one review. `on_run` is called once the run exists (or the existing run
/// for an unchanged candidate is found), before any agent starts.
pub fn execute(
    cx: &Context,
    opts: &Options,
    on_run: &dyn Fn(&str, bool),
) -> Result<Executed, RunError> {
    if let Some(f) = opts.feature
        && (!id_ok(f) || f.starts_with('-'))
    {
        return Err(RunError::Usage(format!(
            "{f:?} is not a usable feature name"
        )));
    }
    let roots: Vec<PathBuf> = if opts.worktrees.is_empty() {
        vec![cx.paths.root().to_path_buf()]
    } else {
        opts.worktrees.to_vec()
    };
    for r in &roots {
        if !r.is_dir() {
            return Err(RunError::Usage(format!(
                "worktree {} is not a directory",
                r.display()
            )));
        }
    }
    let base = match opts.base {
        Some(b) => b.to_string(),
        None => default_base(&roots[0]).ok_or_else(|| {
            RunError::Usage(
                "no base ref found (tried origin/main, main, origin/master, master); pass --base"
                    .into(),
            )
        })?,
    };
    let profile = host::resolve(opts.host, cx.env).map_err(|e| RunError::Usage(e.to_string()))?;
    let venv = VibeEnv::new(cx.vars.clone(), false);
    let loaded = load_settings(&venv, &roots[0], &base)?;
    let candidate = match candidate_of(&roots) {
        Ok(c) => c,
        Err(e) => return failed(e),
    };
    let store = Store::new(cx.paths);
    if !opts.explicit {
        match store.existing_run(&candidate, &loaded.branch_point, profile.id, opts.feature) {
            Ok(Some(id)) => {
                on_run(&id, true);
                return existing(cx, &store, &id, opts.record);
            }
            Ok(None) => {}
            Err(e) => return failed(e),
        }
    }
    if let Some(feature) = opts.feature {
        store
            .check_cap(
                feature,
                loaded.settings.limits.runs_per_feature,
                opts.explicit,
            )
            .map_err(RunError::Stopped)?;
    }
    let wts = prepare(&roots, &base, &loaded)?;
    let prior = match opts.feature {
        Some(f) => store.prior(f, &candidate).map_err(RunError::Failed)?,
        None => Vec::new(),
    };
    let dismissed = match opts.feature {
        Some(f) => store.dismissed(f).map_err(RunError::Failed)?,
        None => Vec::new(),
    };
    let handle = store
        .create_run(&NewRun {
            candidate: &candidate,
            base: &loaded.branch_point,
            host: profile.id,
            feature: opts.feature,
            explicit: opts.explicit,
        })
        .map_err(RunError::Failed)?;
    on_run(handle.id(), false);

    let outcome = (|| -> Result<Executed, String> {
        let scratch_lock = Mutex::new(());
        let not_copied = Mutex::new(BTreeSet::new());
        let sh = Shared {
            profile,
            settings: &loaded.settings,
            vars: &cx.vars,
            venv: &venv,
            run_id: handle.id(),
            prior: &prior,
            dismissed: &dismissed,
            wts: &wts,
            scratch_lock: &scratch_lock,
            not_copied: &not_copied,
        };
        let mut stages: Vec<Stage> = Vec::new();
        let mut raised: Vec<Raised> = Vec::new();
        let mut human: Vec<String> = Vec::new();
        let mut record_stage = |r: &stage::StageResult| -> Result<(), String> {
            handle.write_immutable(&format!("stages/{}.json", r.stage.id.as_str()), &r.report)?;
            stages.push(r.stage.clone());
            raised.extend(r.raised.iter().cloned());
            human.extend(r.human_checks.iter().cloned());
            handle.progress(&stages, &raised_findings(&raised))
        };
        match host::check_capabilities(profile) {
            Err(gap) => {
                for r in stage::all_could_not_run(&gap) {
                    record_stage(&r)?;
                }
            }
            Ok(()) => {
                let req = stage::resolve_requirements(&wts[0].root, opts.feature, &cx.vars);
                let req: Requirements = req;
                stage::run_stages(&sh, &req, &mut record_stage)?;
            }
        }
        let verified = verify::verify_all(&sh, raised, &mut |live| {
            let _ = handle.progress(&stages, live);
        });
        for (id, why) in &verified.stage_failures {
            if let Some(s) = stages.iter_mut().find(|s| s.id == *id)
                && s.outcome == gate::Outcome::Ran
            {
                s.outcome = gate::Outcome::CouldNotRun(why.clone());
            }
        }
        let live = candidate_of(&roots)?;
        let derived = gate::derive(&Facts {
            reviewed: &candidate,
            live: &live,
            stages: &stages,
            findings: &verified.findings,
            blocking: &loaded.settings.blocking_tiers,
            allow_skip_without_requirements: loaded.settings.skip_without_requirements,
            human_checks: !human.is_empty(),
        });
        let ignored_copy: Vec<String> = not_copied
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect();
        let mut nested: Vec<String> = Vec::new();
        for wt in &wts {
            for n in candidate::nested_repositories(&wt.root)? {
                nested.push(if wts.len() > 1 {
                    format!("{}/{n}", wt.label)
                } else {
                    n
                });
            }
        }
        nested.sort_unstable();
        let closed = report::close(
            &handle,
            cx.paths,
            &report::Outcome {
                run_id: handle.id(),
                host: profile.id,
                candidate: &candidate,
                base: &loaded.branch_point,
                stages: &stages,
                findings: &verified.findings,
                rejected: &verified.rejected,
                settings_ignored: &loaded.ignored,
                ignored_files_not_copied: &ignored_copy,
                nested_repositories: &nested,
                derived: &derived,
            },
            opts.record,
        )?;
        let text = std::fs::read_to_string(&closed.latest)
            .map_err(|e| format!("{}: {e}", closed.latest.display()))?;
        let result: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        Ok(Executed {
            run_id: handle.id().to_string(),
            existing: false,
            state: "done".into(),
            verdict: Some(derived.verdict),
            reason: derived.reason,
            report: Some(closed.report),
            result,
            exit: gate::exit_status(derived.verdict),
        })
    })();
    match outcome {
        Ok(done) => Ok(done),
        Err(e) => {
            let _ = handle.finish(RunState::Failed, None, Some(&e), None);
            Err(RunError::Failed(e))
        }
    }
}
