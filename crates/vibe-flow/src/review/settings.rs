//! Review settings: global first, then a repository `vibe.json` read at the
//! branch point that may only tighten them.
use super::finding::Severity;
use serde_json::Value;
use std::path::Path;
use std::process::{Command, Stdio};
use vibe_core::dirs::{Env, Kind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    pub turns: u64,
    pub wall_seconds: u64,
    pub verifiers_parallel: u64,
    pub runs_per_feature: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub blocking_tiers: Vec<Severity>,
    pub sensitive_paths: Vec<String>,
    pub instruction_files: Vec<String>,
    pub rubric_checks: Vec<String>,
    pub limits: Limits,
    pub findings_cap: Option<u64>,
    pub skip_without_requirements: bool,
}

/// What a `review` object sets; absent keys stay `None`.
#[derive(Default)]
struct Partial {
    blocking_tiers: Option<Vec<Severity>>,
    sensitive_paths: Option<Vec<String>>,
    instruction_files: Option<Vec<String>>,
    rubric_checks: Option<Vec<String>>,
    turns: Option<u64>,
    wall_seconds: Option<u64>,
    verifiers_parallel: Option<u64>,
    runs_per_feature: Option<u64>,
    findings_cap: Option<u64>,
    skip_without_requirements: Option<bool>,
}

fn present<'a>(obj: &'a Value, key: &str) -> Option<&'a Value> {
    obj.get(key).filter(|v| !v.is_null())
}

fn positive(v: &Value, key: &str) -> Result<u64, String> {
    v.as_u64()
        .filter(|n| *n >= 1)
        .ok_or_else(|| format!("{key} must be a whole number of at least 1"))
}

fn strings(v: &Value, key: &str) -> Result<Vec<String>, String> {
    v.as_array()
        .ok_or_else(|| format!("{key} must be a list of strings"))?
        .iter()
        .map(|s| {
            s.as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .ok_or_else(|| format!("{key} must hold non-empty strings"))
        })
        .collect()
}

fn parse_partial(review: &Value) -> Result<Partial, String> {
    if !review.is_object() {
        return Err("review must be an object".into());
    }
    let mut p = Partial::default();
    if let Some(v) = present(review, "blocking_tiers") {
        let names = strings(v, "blocking_tiers")?;
        if names.is_empty() {
            return Err("blocking_tiers must name at least one tier".into());
        }
        let mut tiers = Vec::new();
        for name in &names {
            let tier = Severity::parse(name)
                .ok_or_else(|| format!("blocking_tiers: {name:?} is not a tier"))?;
            if !tiers.contains(&tier) {
                tiers.push(tier);
            }
        }
        p.blocking_tiers = Some(tiers);
    }
    for (key, slot) in [
        ("sensitive_paths", &mut p.sensitive_paths),
        ("instruction_files", &mut p.instruction_files),
        ("rubric_checks", &mut p.rubric_checks),
    ] {
        if let Some(v) = present(review, key) {
            *slot = Some(strings(v, key)?);
        }
    }
    if let Some(limits) = present(review, "limits") {
        if !limits.is_object() {
            return Err("limits must be an object".into());
        }
        for (key, slot) in [
            ("turns", &mut p.turns),
            ("wall_seconds", &mut p.wall_seconds),
            ("verifiers_parallel", &mut p.verifiers_parallel),
            ("runs_per_feature", &mut p.runs_per_feature),
        ] {
            if let Some(v) = present(limits, key) {
                *slot = Some(positive(v, &format!("limits.{key}"))?);
            }
        }
    }
    if let Some(v) = present(review, "findings_cap") {
        p.findings_cap = Some(positive(v, "findings_cap")?);
    }
    if let Some(v) = present(review, "skip_without_requirements") {
        p.skip_without_requirements = Some(
            v.as_bool()
                .ok_or("skip_without_requirements must be a boolean")?,
        );
    }
    Ok(p)
}

fn union(base: &mut Vec<String>, extra: Vec<String>) {
    for item in extra {
        if !base.contains(&item) {
            base.push(item);
        }
    }
}

impl Settings {
    pub fn defaults() -> Self {
        Self {
            blocking_tiers: vec![Severity::MustFix],
            sensitive_paths: Vec::new(),
            instruction_files: Vec::new(),
            rubric_checks: Vec::new(),
            limits: Limits {
                turns: 40,
                wall_seconds: 900,
                verifiers_parallel: 4,
                runs_per_feature: 5,
            },
            findings_cap: None,
            skip_without_requirements: false,
        }
    }

    /// Read the `review` object of a store document over the defaults. A
    /// malformed object is refused, never read as looser values.
    pub fn from_store_value(doc: &Value) -> Result<Self, String> {
        let mut s = Self::defaults();
        let Some(review) = present(doc, "review") else {
            return Ok(s);
        };
        let p = parse_partial(review).map_err(|e| format!("store review settings: {e}"))?;
        if let Some(v) = p.blocking_tiers {
            s.blocking_tiers = v;
        }
        if let Some(v) = p.sensitive_paths {
            s.sensitive_paths = v;
        }
        if let Some(v) = p.instruction_files {
            s.instruction_files = v;
        }
        if let Some(v) = p.rubric_checks {
            s.rubric_checks = v;
        }
        s.limits.turns = p.turns.unwrap_or(s.limits.turns);
        s.limits.wall_seconds = p.wall_seconds.unwrap_or(s.limits.wall_seconds);
        s.limits.verifiers_parallel = p.verifiers_parallel.unwrap_or(s.limits.verifiers_parallel);
        s.limits.runs_per_feature = p.runs_per_feature.unwrap_or(s.limits.runs_per_feature);
        s.findings_cap = p.findings_cap.or(s.findings_cap);
        s.skip_without_requirements = p
            .skip_without_requirements
            .unwrap_or(s.skip_without_requirements);
        Ok(s)
    }

    /// Read `<store>/store.json`. A missing file is the defaults; an unreadable
    /// or invalid one is refused.
    pub fn from_store(env: &Env) -> Result<Self, String> {
        let dir = env
            .app_dir("VIBE_STORE", Kind::Config, "vibe")
            .map_err(|e| format!("store location: {e}"))?;
        let path = dir.join("store.json");
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::defaults()),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let doc: Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if !doc.is_object() {
            return Err(format!("{}: must be a JSON object", path.display()));
        }
        if doc.get("v").is_some_and(|v| v != 1) {
            return Err(format!("{}: unsupported store version", path.display()));
        }
        Self::from_store_value(&doc)
    }

    /// Apply a repository's `review` object. It may only tighten: add blocking
    /// tiers, sensitive paths, instruction files and rubric checks, lower
    /// limits, raise the findings cap, and turn the skip flag off. Every
    /// attempt to loosen is ignored and returned as a note.
    pub fn tightened(&self, repo_review: &Value) -> (Self, Vec<String>) {
        let p = match parse_partial(repo_review) {
            Ok(p) => p,
            Err(e) => {
                return (
                    self.clone(),
                    vec![format!("vibe.json review: ignored, {e}")],
                );
            }
        };
        let mut out = self.clone();
        let mut ignored = Vec::new();
        if let Some(tiers) = p.blocking_tiers {
            let dropped: Vec<&str> = self
                .blocking_tiers
                .iter()
                .filter(|t| !tiers.contains(t))
                .map(|t| t.as_str())
                .collect();
            if !dropped.is_empty() {
                ignored.push(format!(
                    "blocking_tiers: removing {} is not allowed",
                    dropped.join(", ")
                ));
            }
            for t in tiers {
                if !out.blocking_tiers.contains(&t) {
                    out.blocking_tiers.push(t);
                }
            }
        }
        if let Some(v) = p.sensitive_paths {
            union(&mut out.sensitive_paths, v);
        }
        if let Some(v) = p.instruction_files {
            union(&mut out.instruction_files, v);
        }
        if let Some(v) = p.rubric_checks {
            union(&mut out.rubric_checks, v);
        }
        for (key, repo, cur) in [
            ("turns", p.turns, &mut out.limits.turns),
            ("wall_seconds", p.wall_seconds, &mut out.limits.wall_seconds),
            (
                "verifiers_parallel",
                p.verifiers_parallel,
                &mut out.limits.verifiers_parallel,
            ),
            (
                "runs_per_feature",
                p.runs_per_feature,
                &mut out.limits.runs_per_feature,
            ),
        ] {
            match repo {
                Some(r) if r < *cur => *cur = r,
                Some(r) if r > *cur => {
                    ignored.push(format!("limits.{key}: raising {cur} to {r} is not allowed"))
                }
                _ => {}
            }
        }
        match (self.findings_cap, p.findings_cap) {
            (None, Some(_)) => ignored
                .push("findings_cap: introducing a cap would verify fewer findings".to_string()),
            (Some(g), Some(r)) if r < g => ignored.push(format!(
                "findings_cap: lowering {g} to {r} would verify fewer findings"
            )),
            (Some(g), Some(r)) if r > g => out.findings_cap = Some(r),
            _ => {}
        }
        match p.skip_without_requirements {
            Some(true) if !self.skip_without_requirements => ignored
                .push("skip_without_requirements: allowing the skip is not allowed".to_string()),
            Some(false) => out.skip_without_requirements = false,
            _ => {}
        }
        (out, ignored)
    }
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The merge-base of HEAD and `base`: the commit the settings are read at.
pub fn branch_point(root: &Path, base: &str) -> Result<String, String> {
    if base.is_empty() || base.starts_with('-') {
        return Err(format!("{base:?} is not a usable base ref"));
    }
    let sha = git(root, &["merge-base", "HEAD", base])
        .map_err(|e| format!("no branch point against {base}: {e}"))?;
    Ok(sha.trim().to_string())
}

/// The `review` object of `vibe.json` as committed at `rev`. `Ok(None)` when
/// the file or the key is absent at that commit.
pub fn read_repo_review(root: &Path, rev: &str) -> Result<Option<Value>, String> {
    let listed = git(root, &["ls-tree", "--name-only", rev, "--", "vibe.json"])?;
    if listed.trim().is_empty() {
        return Ok(None);
    }
    let text = git(root, &["show", &format!("{rev}:vibe.json")])?;
    let doc: Value = serde_json::from_str(&text).map_err(|e| format!("vibe.json at {rev}: {e}"))?;
    Ok(doc.get("review").cloned())
}

/// The settings a run uses, and what it ignored to stay tight.
#[derive(Debug)]
pub struct Loaded {
    pub settings: Settings,
    pub ignored: Vec<String>,
    pub branch_point: String,
}

pub fn load(env: &Env, root: &Path, base: &str) -> Result<Loaded, String> {
    let global = Settings::from_store(env)?;
    let branch_point = branch_point(root, base)?;
    let (settings, ignored) = match read_repo_review(root, &branch_point) {
        Ok(Some(review)) => global.tightened(&review),
        Ok(None) => (global, Vec::new()),
        Err(e) => (global, vec![format!("vibe.json at the branch point: {e}")]),
    };
    Ok(Loaded {
        settings,
        ignored,
        branch_point,
    })
}
