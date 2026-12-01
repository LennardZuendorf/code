//! Workspace status for `vibe task list` and `vibe task status` (design §5.6).
//!
//! Read-only. Each workspace becomes one [`Row`]; anything that cannot be read (a missing
//! root, a corrupt cursor, a deleted main checkout) is a `problem` on that row and never
//! aborts the listing. The cursor is read through the flow tool's own reader, rooted at the
//! workspace, so one workspace's cursor is never read through another's root.
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use vibe_core::dirs::Env;
use vibe_flow::cursor;
use vibe_flow::paths::FlowPaths;

use super::git;
use super::registry::{self, Entry, Repo, State};
use crate::flow::FlowEnv;
use crate::paths::Paths;

/// A workspace is stale after this many days without a ledger event.
pub const STALE_DAYS: u64 = 14;
/// How many recent transitions a row carries.
pub const TRANSITIONS: usize = 5;

/// One repository of a workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoRow {
    /// The folder name.
    pub name: String,
    /// The branch checked out in the worktree.
    pub branch: String,
    /// Commits on the worktree branch that the base does not have.
    pub ahead: Option<u32>,
    /// Commits on the base that the worktree branch does not have.
    pub behind: Option<u32>,
    /// Uncommitted files in the worktree.
    pub uncommitted: usize,
}

/// One workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The workspace id.
    pub id: String,
    /// `ready`, or `incomplete` when creation was interrupted.
    pub state: String,
    /// The cursor's flow, `idle` when absent, `unknown` when unreadable.
    pub flow: String,
    /// The cursor's phase, with the same fallbacks.
    pub phase: String,
    /// The cursor's feature.
    pub feature: Option<String>,
    /// The repositories, primary first.
    pub repos: Vec<RepoRow>,
    /// Uncommitted files across every repository.
    pub uncommitted: usize,
    /// Whole days since the last ledger event.
    pub age_days: Option<u64>,
    /// True when the age exceeds [`STALE_DAYS`].
    pub stale: bool,
    /// Everything that could not be read or is broken.
    pub problems: Vec<String>,
    /// The last [`TRANSITIONS`] ledger transitions, oldest first, as `<ts> <from> -> <to>`.
    pub transitions: Vec<String>,
}

/// Collects the rows for `id`, or for every workspace when `id` is `None`.
pub fn collect(env: &Env, paths: &Paths, id: Option<&str>) -> Result<Vec<Row>, String> {
    collect_at(env, paths, id, now_secs())
}

/// [`collect`] with the clock injected.
pub fn collect_at(
    env: &Env,
    paths: &Paths,
    id: Option<&str>,
    now: u64,
) -> Result<Vec<Row>, String> {
    let registry = registry::load(paths)?;
    match id {
        Some(id) => {
            let entry = registry
                .find(id)
                .ok_or_else(|| format!("no workspace {id:?}"))?;
            Ok(vec![row(env, entry, now)])
        }
        None => Ok(registry
            .workspaces
            .iter()
            .map(|entry| row(env, entry, now))
            .collect()),
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn row(env: &Env, entry: &Entry, now: u64) -> Row {
    let mut problems = Vec::new();
    let mut flow = "unknown".to_string();
    let mut phase = "unknown".to_string();
    let mut feature = None;
    let mut transitions = Vec::new();
    let mut age_days = None;

    if entry.root.is_dir() {
        let flow_paths = FlowPaths::resolve(Some(&entry.root), None, &entry.root, &FlowEnv(env));
        match cursor::read_cursor(&flow_paths) {
            Ok(c) => {
                flow = c.flow;
                phase = c.phase;
                feature = c.feature.as_str().map(str::to_owned);
            }
            Err(e) => problems.push(e),
        }
        let ledger = ledger(&flow_paths.ledger_path());
        transitions = ledger.transitions;
        if let Some(p) = ledger.problem {
            problems.push(p);
        }
        age_days = ledger
            .last_ts
            .or(ledger.mtime)
            .or_else(|| parse_ts(&entry.created))
            .map(|then| now.saturating_sub(then) / 86_400);
    } else {
        problems.push(format!(
            "workspace root {} is missing",
            entry.root.display()
        ));
    }

    let repos: Vec<RepoRow> = entry
        .repos
        .iter()
        .map(|repo| repo_row(repo, &entry.branch, &mut problems))
        .collect();
    let uncommitted = repos.iter().map(|r| r.uncommitted).sum();
    Row {
        id: entry.id.clone(),
        state: match entry.state {
            State::Ready => "ready",
            State::Creating => "incomplete",
        }
        .to_string(),
        flow,
        phase,
        feature,
        repos,
        uncommitted,
        age_days,
        stale: age_days.is_some_and(|d| d > STALE_DAYS),
        problems,
        transitions,
    }
}

fn repo_row(repo: &Repo, branch: &str, problems: &mut Vec<String>) -> RepoRow {
    let mut out = RepoRow {
        name: repo.name.clone(),
        branch: branch.to_string(),
        ahead: None,
        behind: None,
        uncommitted: 0,
    };
    let main_ok = repo.main_checkout.is_dir();
    if !main_ok {
        problems.push(format!(
            "{}: main checkout {} is missing",
            repo.name,
            repo.main_checkout.display()
        ));
    }
    if !repo.path.is_dir() {
        problems.push(format!(
            "{}: worktree {} is missing",
            repo.name,
            repo.path.display()
        ));
        return out;
    }
    if !main_ok {
        return out; // git cannot resolve a worktree whose repository is gone
    }
    match git::head_branch(&repo.path) {
        Ok(Some(b)) => out.branch = b,
        Ok(None) => out.branch = "(detached)".to_string(),
        Err(e) => {
            problems.push(format!("{}: {e}", repo.name));
            return out;
        }
    }
    match git::changes(&repo.path) {
        Ok(changes) => out.uncommitted = changes.len(),
        Err(e) => problems.push(format!("{}: {e}", repo.name)),
    }
    let range = format!("{}...HEAD", repo.base);
    match git::run(&repo.path, &["rev-list", "--left-right", "--count", &range]) {
        Ok(text) => {
            let mut parts = text.split_whitespace().map(|n| n.parse::<u32>().ok());
            if let (Some(Some(behind)), Some(Some(ahead))) = (parts.next(), parts.next()) {
                out.behind = Some(behind);
                out.ahead = Some(ahead);
            } else {
                problems.push(format!("{}: unreadable rev-list output", repo.name));
            }
        }
        Err(e) => problems.push(format!(
            "{}: base {} not comparable: {e}",
            repo.name, repo.base
        )),
    }
    out
}

/// What the ledger tells.
struct Ledger {
    transitions: Vec<String>,
    /// The timestamp of the last readable line, in epoch seconds.
    last_ts: Option<u64>,
    /// The file's modification time, in epoch seconds.
    mtime: Option<u64>,
    problem: Option<String>,
}

fn ledger(path: &Path) -> Ledger {
    let mut out = Ledger {
        transitions: Vec::new(),
        last_ts: None,
        mtime: None,
        problem: None,
    };
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == ErrorKind::NotFound => return out,
        Err(e) => {
            out.problem = Some(format!("ledger {}: {e}", path.display()));
            return out;
        }
    };
    out.mtime = fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    let events: Vec<(String, String, String)> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|v| {
            let field = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
            Some((field("ts")?, field("from")?, field("to")?))
        })
        .collect();
    out.last_ts = events.last().and_then(|(ts, _, _)| parse_ts(ts));
    let skip = events.len().saturating_sub(TRANSITIONS);
    out.transitions = events
        .into_iter()
        .skip(skip)
        .map(|(ts, from, to)| format!("{ts} {from} -> {to}"))
        .collect();
    out
}

/// Epoch seconds of `YYYY-MM-DDTHH:MM:SSZ`; `None` for any other shape.
fn parse_ts(ts: &str) -> Option<u64> {
    let b = ts.as_bytes();
    if b.len() != 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'Z'
    {
        return None;
    }
    let num = |a: usize, z: usize| ts.get(a..z)?.parse::<i64>().ok();
    let (y, m, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, s) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    // Howard Hinnant's days_from_civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + h * 3_600 + mi * 60 + s).ok()
}

/// Whether any row has a problem.
pub fn has_problems(rows: &[Row]) -> bool {
    rows.iter().any(|r| !r.problems.is_empty())
}

/// The v1 JSON document.
pub fn render_json(rows: &[Row]) -> String {
    let workspaces: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.id,
                "state": r.state,
                "flow": r.flow,
                "phase": r.phase,
                "feature": r.feature,
                "repos": r.repos.iter().map(|p| json!({
                    "name": p.name,
                    "branch": p.branch,
                    "ahead": p.ahead,
                    "behind": p.behind,
                    "uncommitted": p.uncommitted,
                })).collect::<Vec<_>>(),
                "uncommitted": r.uncommitted,
                "age_days": r.age_days,
                "stale": r.stale,
                "problems": r.problems,
                "transitions": r.transitions,
            })
        })
        .collect();
    let mut text = json!({"v": 1, "workspaces": workspaces}).to_string();
    text.push('\n');
    text
}

fn flow_label(r: &Row) -> String {
    if r.flow == r.phase {
        r.flow.clone()
    } else {
        format!("{}.{}", r.flow, r.phase)
    }
}

fn age_label(r: &Row) -> String {
    match (r.age_days, r.stale) {
        (None, _) => "-".to_string(),
        (Some(d), true) => format!("{d}d stale"),
        (Some(d), false) => format!("{d}d"),
    }
}

/// The human table; `detail` adds per-repo rows and transitions (`status`).
pub fn render_table(rows: &[Row], detail: bool) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let cells: Vec<[String; 7]> = rows
        .iter()
        .map(|r| {
            [
                r.id.clone(),
                r.state.clone(),
                flow_label(r),
                r.feature.clone().unwrap_or_else(|| "-".to_string()),
                r.repos.len().to_string(),
                r.uncommitted.to_string(),
                age_label(r),
            ]
        })
        .collect();
    let head = [
        "ID",
        "STATE",
        "FLOW",
        "FEATURE",
        "REPOS",
        "UNCOMMITTED",
        "AGE",
    ];
    let mut widths = head.map(str::len);
    for row in &cells {
        for (w, c) in widths.iter_mut().zip(row) {
            *w = (*w).max(c.chars().count());
        }
    }
    let line = |row: &[String]| {
        let mut s = String::new();
        for (i, (cell, w)) in row.iter().zip(widths).enumerate() {
            if i > 0 {
                s.push_str("  ");
            }
            s.push_str(cell);
            if i + 1 < widths.len() {
                s.extend(std::iter::repeat_n(
                    ' ',
                    w.saturating_sub(cell.chars().count()),
                ));
            }
        }
        s
    };
    let mut out = String::new();
    out.push_str(&line(&head.map(str::to_string)));
    out.push('\n');
    for (r, row) in rows.iter().zip(&cells) {
        out.push_str(&line(row));
        out.push('\n');
        for p in &r.problems {
            out.push_str(&format!("  problem: {p}\n"));
        }
        if detail {
            for repo in &r.repos {
                let count = |n: Option<u32>| n.map_or("?".to_string(), |n| n.to_string());
                out.push_str(&format!(
                    "  repo {}  branch {}  ahead {}  behind {}  uncommitted {}\n",
                    repo.name,
                    repo.branch,
                    count(repo.ahead),
                    count(repo.behind),
                    repo.uncommitted
                ));
            }
            for t in &r.transitions {
                out.push_str(&format!("  transition: {t}\n"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::parse_ts;

    #[test]
    fn parses_rfc3339_seconds() {
        assert_eq!(parse_ts("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_ts("2000-03-01T00:00:01Z"), Some(951_868_801));
        assert_eq!(parse_ts("2026-11-29T10:00:00"), None);
        assert_eq!(parse_ts("2026-13-29T10:00:00Z"), None);
        assert_eq!(parse_ts("garbage"), None);
    }
}
