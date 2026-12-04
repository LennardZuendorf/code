//! Per-finding verification: one fresh agent tries to disprove each finding.
//!
//! Verifiers start highest severity first, at most `limits.verifiers_parallel`
//! at a time. A rejected finding leaves the report; a disputed one states what
//! a human must check and never blocks.
//!
//! A verifier that cannot answer leaves its finding `disputed` with the check
//! "could not be verified": that never blocks, so when the finding was in a
//! blocking tier (`settings.blocking_tiers`) its stage is also
//! `could_not_run`, and the run cannot pass. The findings cap works the same
//! way: past it the lowest severities, blocking tiers last, are `disputed`
//! with the check "not verified: findings cap", and a blocking-tier finding
//! that falls past the cap fails closed.
use super::brief::{self, BriefContext, Role};
use super::finding::{Finding, FindingVerdict, Severity, StageId};
use super::stage::{Raised, Shared, ask, changed_for, diff_for, tier, workspace};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

/// The check a finding carries when no verifier could judge it.
pub const CHECK_UNVERIFIED: &str = "could not be verified";
/// The check a finding carries when the findings cap left it out.
pub const CHECK_CAP: &str = "not verified: findings cap";

#[derive(Debug)]
pub struct Verified {
    /// Findings that stay in the report, in raised order.
    pub findings: Vec<Finding>,
    /// Findings a verifier disproved.
    pub rejected: Vec<Finding>,
    /// Stages that cannot count as having run, with the reason.
    pub stage_failures: Vec<(StageId, String)>,
}

#[derive(Debug)]
struct Answer {
    verdict: FindingVerdict,
    severity: Option<Severity>,
    check: Option<String>,
    acknowledged: bool,
}

fn parse_answer(v: &Value) -> Result<Answer, Vec<String>> {
    let mut errors = Vec::new();
    let verdict = match v.get("verdict").and_then(Value::as_str) {
        Some("confirmed") => Some(FindingVerdict::Confirmed),
        Some("rejected") => Some(FindingVerdict::Rejected),
        Some("disputed") => Some(FindingVerdict::Disputed),
        other => {
            errors.push(format!(
                "verdict must be confirmed, rejected or disputed, got {other:?}"
            ));
            None
        }
    };
    let severity = match v.get("severity") {
        None | Some(Value::Null) => None,
        Some(s) => match s.as_str().and_then(Severity::parse) {
            Some(s) => Some(s),
            None => {
                errors.push("severity must be must_fix, should_fix or could_fix".into());
                None
            }
        },
    };
    let check = match v.get("check") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(_) => {
            errors.push("check must be a non-empty string".into());
            None
        }
    };
    let acknowledged = match v.get("acknowledged") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            errors.push("acknowledged must be a boolean".into());
            false
        }
    };
    if verdict == Some(FindingVerdict::Disputed) && check.is_none() {
        errors.push("a disputed verdict needs a check: the one thing a human must check".into());
    }
    match (verdict, errors.is_empty()) {
        (Some(verdict), true) => Ok(Answer {
            verdict,
            severity,
            check,
            acknowledged,
        }),
        _ => Err(errors),
    }
}

const TASK: &str = "Try to disprove the finding above. Read the cited code and what it calls. Answer confirmed when the code behaves as claimed, rejected when it does not, disputed when you can neither confirm nor reject it. A disputed answer must name, in check, the one thing a human must check. Re-rate severity only when the rubric says the finding is rated wrongly. Set acknowledged to true only when the ticket or spec already discloses the finding in full.";

const RERAISED: &str = "A person dismissed this finding earlier. The reviewer raised it again and says the code got worse since. Reject it unless the code now shows a worse defect than when it was dismissed.\n";

fn verify_one(sh: &Shared, idx: usize, raised: &Raised) -> Result<Answer, String> {
    let ws = workspace(sh, &raised.wts, &format!("v{idx}"))?;
    let primary = &sh.wts[raised.wts[0]];
    let (changed, sensitive) = changed_for(sh, &raised.wts);
    let diff = diff_for(sh, &raised.wts);
    let brief = brief::for_role(
        Role::Verifier,
        &BriefContext {
            settings: sh.settings,
            instructions: &primary.instructions,
            changed_files: &changed,
            sensitive_changes: &sensitive,
            diff: &diff,
            prior: &[],
            dismissed: &[],
            requirement: None,
            under_verification: Some(&raised.finding),
            untrusted: &[],
        },
    );
    let mut prompt = brief.text().to_string();
    if raised.reraised {
        prompt.push_str("\n## Earlier dismissal\n");
        prompt.push_str(RERAISED);
    }
    prompt.push_str("\n## Your task\n");
    prompt.push_str(&ws.layout);
    prompt.push_str(TASK);
    prompt.push('\n');
    ask(sh, &ws.cwd, &prompt, tier(sh, "sonnet"), &parse_answer).map(|(a, _)| a)
}

fn unverified(f: &mut Finding, check: &str) {
    f.verdict = FindingVerdict::Disputed;
    f.check = Some(check.to_string());
}

/// Verify every finding. `progress` sees the live findings (pending ones
/// included, rejected ones left out) after each verification lands.
pub fn verify_all(
    sh: &Shared,
    raised: Vec<Raised>,
    progress: &mut dyn FnMut(&[Finding]),
) -> Verified {
    let mut current: Vec<Finding> = raised.iter().map(|r| r.finding.clone()).collect();
    let mut order: Vec<usize> = (0..raised.len()).collect();
    let blocks = |s: Severity| sh.settings.blocking_tiers.contains(&s);
    order.sort_by_key(|i| {
        let f = &current[*i];
        (!blocks(f.severity), f.severity, f.pre_existing, *i)
    });
    let verify_n = sh
        .settings
        .findings_cap
        .map_or(order.len(), |c| usize::try_from(c).unwrap_or(usize::MAX))
        .min(order.len());
    let mut stage_failures: Vec<(StageId, String)> = Vec::new();
    for i in &order[verify_n..] {
        let f = &mut current[*i];
        let blocking = blocks(f.severity);
        let tier = f.severity.as_str();
        let stage = f.stage;
        unverified(f, CHECK_CAP);
        if blocking {
            stage_failures.push((
                stage,
                format!("a {tier} finding was left unverified by the findings cap ({CHECK_CAP})"),
            ));
        }
    }
    let queue: VecDeque<usize> = order[..verify_n].iter().copied().collect();
    let queue_len = queue.len();
    let next = AtomicUsize::new(0);
    let workers = usize::try_from(sh.settings.limits.verifiers_parallel)
        .unwrap_or(1)
        .clamp(1, queue_len.max(1));
    let (tx, rx) = mpsc::channel::<(usize, Result<Answer, String>)>();
    let mut rejected_idx: Vec<usize> = Vec::new();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let tx = tx.clone();
            let queue = &queue;
            let next = &next;
            let raised = &raised;
            scope.spawn(move || {
                loop {
                    let k = next.fetch_add(1, Ordering::SeqCst);
                    let Some(idx) = queue.get(k).copied() else {
                        break;
                    };
                    let answer = verify_one(sh, idx, &raised[idx]);
                    if tx.send((idx, answer)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        for (idx, answer) in rx {
            let tier = raised[idx].finding.severity;
            let blocking = blocks(tier);
            let f = &mut current[idx];
            match answer {
                Ok(a) => {
                    if let Some(s) = a.severity {
                        f.severity = s;
                    }
                    f.verdict = a.verdict;
                    match a.verdict {
                        FindingVerdict::Rejected => rejected_idx.push(idx),
                        FindingVerdict::Confirmed => {
                            f.acknowledged = a.acknowledged;
                            f.check = a.check;
                        }
                        _ => f.check = a.check,
                    }
                }
                Err(e) => {
                    let stage = f.stage;
                    unverified(f, CHECK_UNVERIFIED);
                    if blocking {
                        stage_failures.push((
                            stage,
                            format!("a {} finding could not be verified: {e}", tier.as_str()),
                        ));
                    }
                }
            }
            let live: Vec<Finding> = current
                .iter()
                .filter(|f| f.verdict != FindingVerdict::Rejected)
                .cloned()
                .collect();
            progress(&live);
        }
    });
    rejected_idx.sort_unstable();
    let rejected = rejected_idx.iter().map(|i| current[*i].clone()).collect();
    let findings = current
        .into_iter()
        .filter(|f| f.verdict != FindingVerdict::Rejected)
        .collect();
    Verified {
        findings,
        rejected,
        stage_failures,
    }
}
