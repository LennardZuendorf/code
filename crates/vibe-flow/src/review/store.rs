//! The run store: `.vibe/run/flow/reviews/<run_id>/`.
//!
//! One directory per review run. `status.json` is the only mutable file and is
//! replaced atomically; stage reports and the result are immutable. A run holds
//! its own `run.lock`, never the runtime lock: that lock is non-blocking and
//! would stall every cursor write for the length of a review.
use super::finding::{Finding, FindingVerdict, id_ok};
use super::gate::{Stage, Verdict};
use crate::paths::FlowPaths;
use crate::runtime::{confined, immutable};
use serde_json::{Value, json};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};
use vibe_core::fs::write_atomic;
use vibe_core::lock::{Acquired, Lock, STALE, verify_path};

/// The longest a fetch may wait for a run to close.
pub const MAX_WAIT: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(500);

pub fn clamp_wait(wait: Duration) -> Duration {
    wait.min(MAX_WAIT)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    Done,
    Failed,
}

impl RunState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

pub struct NewRun<'a> {
    pub candidate: &'a str,
    pub base: &'a str,
    pub host: &'a str,
    pub feature: Option<&'a str>,
    /// The caller passed an explicit instruction to run; the run is not automatic.
    pub explicit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PriorState {
    Open,
    Dismissed,
}

/// A finding from an earlier run, carried into the next brief with its state.
#[derive(Debug)]
pub struct Prior {
    pub finding: Finding,
    pub state: PriorState,
}

pub struct Store<'a> {
    paths: &'a FlowPaths,
}

fn run_id_ok(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("rev-") else {
        return false;
    };
    let Some((hex, n)) = rest.split_once('-') else {
        return false;
    };
    hex.len() == 12
        && hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && !n.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
}

fn prefix_of(candidate: &str) -> Result<String, String> {
    candidate
        .strip_prefix("git-object:")
        .filter(|h| {
            h.len() >= 12
                && h.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        .map(|h| h[..12].to_string())
        .ok_or_else(|| format!("{candidate:?} is not a candidate digest"))
}

fn sequence(id: &str) -> u64 {
    id.rsplit('-')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn safe_name(name: &str) -> bool {
    id_ok(name)
}

fn now() -> String {
    crate::cursor::now_utc_seconds()
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn counts(findings: &[Finding]) -> Value {
    let n = |v: FindingVerdict| findings.iter().filter(|f| f.verdict == v).count();
    json!({
        "total": findings.len(),
        "pending": n(FindingVerdict::Pending),
        "confirmed": n(FindingVerdict::Confirmed),
        "disputed": n(FindingVerdict::Disputed),
        "rejected": n(FindingVerdict::Rejected),
    })
}

impl<'a> Store<'a> {
    pub fn new(paths: &'a FlowPaths) -> Self {
        Self { paths }
    }

    fn reviews_dir(&self) -> Result<PathBuf, String> {
        let dir = self.paths.reviews_dir();
        confined(self.paths, &dir)?;
        Ok(dir)
    }

    fn run_path(&self, id: &str) -> Result<PathBuf, String> {
        if !run_id_ok(id) {
            return Err(format!("{id:?} is not a review run id"));
        }
        let dir = self.reviews_dir()?.join(id);
        confined(self.paths, &dir)?;
        Ok(dir)
    }

    /// Run ids in order: by candidate prefix, then sequence number.
    pub fn list_runs(&self) -> Result<Vec<String>, String> {
        let dir = self.reviews_dir()?;
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        };
        let mut ids: Vec<String> = entries
            .filter_map(Result::ok)
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| run_id_ok(n))
            .collect();
        ids.sort_by_key(|id| (id[4..16].to_string(), sequence(id)));
        Ok(ids)
    }

    fn raw_status(&self, id: &str) -> Result<Value, String> {
        read_json(&self.run_path(id)?.join("status.json"))
    }

    /// The status of a run. An open run is reported `failed` when its lock is
    /// gone (the engine ended without a result) and `stalled` when its lock has
    /// not been refreshed within the heartbeat window.
    pub fn status(&self, id: &str) -> Result<Value, String> {
        let mut st = self.raw_status(id)?;
        if st["state"] == "running" {
            let lock = self.run_path(id)?.join("run.lock");
            match fs::metadata(&lock).and_then(|m| m.modified()) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    st["state"] = json!("failed");
                    st["reason"] = json!("the run ended without a result");
                }
                Ok(modified)
                    if SystemTime::now()
                        .duration_since(modified)
                        .unwrap_or_default()
                        > STALE =>
                {
                    st["state"] = json!("stalled");
                    st["reason"] = json!("no heartbeat for over a minute; inspect the holder");
                }
                _ => {}
            }
        }
        Ok(st)
    }

    /// The status of a listed run, or `None` when its `status.json` is missing
    /// or unparseable (a half-created or damaged run). Confinement failures
    /// still error.
    fn readable(&self, id: &str, live: bool) -> Result<Option<Value>, String> {
        if read_json(&self.run_path(id)?.join("status.json")).is_err() {
            return Ok(None);
        }
        Ok(if live {
            self.status(id).ok()
        } else {
            self.raw_status(id).ok()
        })
    }

    pub fn fetch(&self, id: &str, wait: Duration) -> Result<Value, String> {
        self.fetch_polling(id, wait, POLL)
    }

    /// Wait up to `wait` (capped) for the run to leave `running`.
    pub fn fetch_polling(&self, id: &str, wait: Duration, poll: Duration) -> Result<Value, String> {
        let end = Instant::now() + clamp_wait(wait);
        loop {
            let st = self.status(id)?;
            let left = end.saturating_duration_since(Instant::now());
            if st["state"] != "running" || left.is_zero() {
                return Ok(st);
            }
            sleep(poll.min(left));
        }
    }

    /// The newest run a new request may reuse: same candidate, base (the
    /// resolved branch point SHA), host and feature, and either open or done with a complete verdict. A
    /// `human_needed`, failed or stalled run is never reused. A done run is
    /// reused only when it finished after the feature's latest dismissal.
    pub fn existing_run(
        &self,
        candidate: &str,
        base: &str,
        host: &str,
        feature: Option<&str>,
    ) -> Result<Option<String>, String> {
        let prefix = prefix_of(candidate)?;
        let dismissed_at = match feature {
            Some(f) => self.dismissed_at(f)?,
            None => None,
        };
        for id in self.list_runs()?.into_iter().rev() {
            if id[4..16] != prefix {
                continue;
            }
            let Some(st) = self.readable(&id, true)? else {
                continue;
            };
            if st["candidate"]["digest"] == candidate
                && st["candidate"]["base"] == base
                && st["host"] == host
                && st["feature"].as_str() == feature
                && reusable(&st)
                && !outdated_by(&st, dismissed_at.as_deref())
            {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// Runs for `feature` that no explicit instruction started.
    pub fn automatic_runs(&self, feature: &str) -> Result<u64, String> {
        let mut n = 0;
        for id in self.list_runs()? {
            let Some(st) = self.readable(&id, false)? else {
                continue;
            };
            if st["feature"] == feature && st["explicit"] != true {
                n += 1;
            }
        }
        Ok(n)
    }

    pub fn check_cap(&self, feature: &str, cap: u64, explicit: bool) -> Result<(), String> {
        if explicit {
            return Ok(());
        }
        let n = self.automatic_runs(feature)?;
        if n >= cap {
            return Err(format!(
                "{n} automatic reviews already ran for {feature} (limit {cap}); pass --continue to run another"
            ));
        }
        Ok(())
    }

    pub fn create_run(&self, new: &NewRun) -> Result<RunHandle, String> {
        self.create_run_with(new, &|_| {})
    }

    #[doc(hidden)]
    pub fn create_run_with(
        &self,
        new: &NewRun,
        before_lock: &dyn Fn(&Path),
    ) -> Result<RunHandle, String> {
        let prefix = prefix_of(new.candidate)?;
        if let Some(f) = new.feature.filter(|f| !safe_name(f)) {
            return Err(format!("{f:?} is not a usable feature name"));
        }
        let reviews = self.reviews_dir()?;
        fs::create_dir_all(&reviews).map_err(|e| format!("{}: {e}", reviews.display()))?;
        let mut n = self
            .list_runs()?
            .iter()
            .filter(|id| id[4..16] == prefix)
            .map(|id| sequence(id))
            .max()
            .unwrap_or(0)
            + 1;
        let (id, dir) = loop {
            let id = format!("rev-{prefix}-{n}");
            let dir = reviews.join(&id);
            confined(self.paths, &dir)?;
            match fs::create_dir(&dir) {
                Ok(()) => break (id, dir),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 10_000 => n += 1,
                Err(e) => return Err(format!("{}: {e}", dir.display())),
            }
        };
        let discard = |dir: &Path| {
            let _ = fs::remove_dir_all(dir);
        };
        before_lock(&dir);
        let lock_path = dir.join("run.lock");
        let lock = match Lock::acquire(&lock_path, STALE) {
            Ok(Acquired::Got(lock)) => lock,
            Ok(Acquired::Busy) => {
                discard(&dir);
                return Err(format!("{id}: the run lock is already held"));
            }
            Err(e) => {
                discard(&dir);
                return Err(e.to_string());
            }
        };
        let started = now();
        let doc = json!({
            "v": 1, "run_id": id, "state": "running",
            "candidate": { "digest": new.candidate, "base": new.base },
            "host": new.host, "feature": new.feature, "explicit": new.explicit,
            "started": started, "updated": started,
            "stages": [], "findings": [], "counts": counts(&[]),
            "verdict": null, "reason": null, "report": null
        });
        let handle = RunHandle {
            id,
            dir: dir.clone(),
            lock_path,
            paths: self.paths.clone(),
            _lock: lock,
        };
        if let Err(e) = handle.write_status(&doc) {
            drop(handle);
            discard(&dir);
            return Err(e);
        }
        Ok(handle)
    }

    fn dismissed_path(&self, feature: &str) -> Result<PathBuf, String> {
        if !safe_name(feature) {
            return Err(format!("{feature:?} is not a usable feature name"));
        }
        let path = self
            .reviews_dir()?
            .join(format!("dismissed-{feature}.json"));
        confined(self.paths, &path)?;
        Ok(path)
    }

    /// Every id dismissed for `feature`, whether or not a run raised it.
    pub fn dismissed(&self, feature: &str) -> Result<Vec<String>, String> {
        let path = self.dismissed_path(feature)?;
        match fs::read_to_string(&path) {
            Ok(text) => {
                let doc: Value =
                    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(doc["ids"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// When the latest dismissal for `feature` was recorded, if it was.
    fn dismissed_at(&self, feature: &str) -> Result<Option<String>, String> {
        let path = self.dismissed_path(feature)?;
        match fs::read_to_string(&path) {
            Ok(text) => {
                let doc: Value =
                    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(doc["at"].as_str().map(str::to_string))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Record that a finding was dismissed; it is not raised again. A done
    /// run that finished before this moment is no longer reused.
    pub fn dismiss(&self, feature: &str, finding_id: &str) -> Result<(), String> {
        if !id_ok(finding_id) {
            return Err(format!("{finding_id:?} is not a finding id"));
        }
        let mut ids = self.dismissed(feature)?;
        if !ids.iter().any(|i| i == finding_id) {
            ids.push(finding_id.to_string());
        }
        ids.sort();
        let path = self.dismissed_path(feature)?;
        fs::create_dir_all(path.parent().ok_or("missing parent")?).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(&json!({ "v": 1, "ids": ids, "at": now() }))
            .map_err(|e| e.to_string())?;
        write_atomic(&path, &text).map_err(|e| e.to_string())
    }

    /// Findings of the latest finished run for `feature` on a different
    /// candidate, each with its state.
    pub fn prior(&self, feature: &str, current_candidate: &str) -> Result<Vec<Prior>, String> {
        let mut latest: Option<(String, String)> = None;
        for id in self.list_runs()? {
            let Some(st) = self.readable(&id, false)? else {
                continue;
            };
            if st["state"] != "done"
                || st["feature"] != feature
                || st["candidate"]["digest"] == current_candidate
            {
                continue;
            }
            let key = st["updated"].as_str().unwrap_or_default().to_string();
            if latest.as_ref().is_none_or(|(k, _)| key >= *k) {
                latest = Some((key, id));
            }
        }
        let Some((_, id)) = latest else {
            return Ok(Vec::new());
        };
        let result = self.run_path(&id)?.join("latest.json");
        if !result.is_file() {
            return Ok(Vec::new());
        }
        let doc = read_json(&result)?;
        let dismissed = self.dismissed(feature)?;
        let mut out = Vec::new();
        for f in doc["findings"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let finding = Finding::from_result(f).map_err(|e| format!("{id}: {e}"))?;
            let state = if dismissed.contains(&finding.id) {
                PriorState::Dismissed
            } else {
                PriorState::Open
            };
            out.push(Prior { finding, state });
        }
        Ok(out)
    }
}

/// A run in progress. It owns the run lock; dropping it without finishing
/// leaves the status `running`, which readers report as `failed`.
pub struct RunHandle {
    id: String,
    dir: PathBuf,
    lock_path: PathBuf,
    paths: FlowPaths,
    _lock: Lock,
}

impl RunHandle {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn write_status(&self, doc: &Value) -> Result<(), String> {
        verify_path(&self.lock_path)?;
        let path = self.dir.join("status.json");
        confined(&self.paths, &path)?;
        let mut text = serde_json::to_vec_pretty(doc).map_err(|e| e.to_string())?;
        text.push(b'\n');
        write_atomic(&path, &text).map_err(|e| e.to_string())
    }

    fn update_status(&self, edit: impl FnOnce(&mut Value)) -> Result<(), String> {
        let mut doc = read_json(&self.dir.join("status.json"))?;
        edit(&mut doc);
        doc["updated"] = json!(now());
        self.write_status(&doc)
    }

    /// Write an immutable record under the run directory. The same bytes may be
    /// written again; different bytes are refused.
    pub fn write_immutable(&self, rel: &str, value: &Value) -> Result<(), String> {
        let rel_path = Path::new(rel);
        let plain = !rel.is_empty()
            && rel_path
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
        if !plain {
            return Err(format!("{rel:?} is not a path inside the run"));
        }
        let mut text = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
        text.push(b'\n');
        immutable(&self.paths, &self.dir.join(rel_path), &text)
    }

    /// Write an immutable text record under the run directory, byte for byte.
    /// The same text may be written again; different text is refused.
    pub fn write_immutable_text(&self, rel: &str, text: &str) -> Result<(), String> {
        let rel_path = Path::new(rel);
        let plain = !rel.is_empty()
            && rel_path
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
        if !plain {
            return Err(format!("{rel:?} is not a path inside the run"));
        }
        immutable(&self.paths, &self.dir.join(rel_path), text.as_bytes())
    }

    /// Publish the stage outcomes and findings so far.
    pub fn progress(&self, stages: &[Stage], findings: &[Finding]) -> Result<(), String> {
        self.update_status(|doc| {
            doc["stages"] = Value::Array(stages.iter().map(Stage::to_value).collect());
            doc["findings"] = Value::Array(findings.iter().map(Finding::to_value).collect());
            doc["counts"] = counts(findings);
        })
    }

    pub fn finish(
        &self,
        state: RunState,
        verdict: Option<Verdict>,
        reason: Option<&str>,
        report: Option<&str>,
    ) -> Result<(), String> {
        self.update_status(|doc| {
            doc["state"] = json!(state.as_str());
            doc["verdict"] = verdict.map_or(Value::Null, |v| json!(v.as_str()));
            doc["reason"] = reason.map_or(Value::Null, |r| json!(r));
            doc["report"] = report.map_or(Value::Null, |r| json!(r));
        })
    }
}

/// A done run is outdated once a dismissal was recorded at or after its last
/// update; the clock has one-second resolution, so a tie counts as outdated.
fn outdated_by(st: &Value, dismissed_at: Option<&str>) -> bool {
    st["state"] == "done"
        && dismissed_at.is_some_and(|at| st["updated"].as_str().unwrap_or_default() <= at)
}

fn reusable(st: &Value) -> bool {
    match st["state"].as_str() {
        Some("running") => true,
        Some("done") => matches!(st["verdict"].as_str(), Some("passed" | "gaps_found")),
        _ => false,
    }
}
