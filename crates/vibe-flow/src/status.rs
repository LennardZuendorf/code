//! `vibe-flow status` (mirrors `commands/status.mjs`; conductor-role Task 2.5).
//!
//! A read-only, line-oriented snapshot of the conductor's position:
//! `state`, `feature`, `next`, `delegate`, `tier`, `artifact`, `evidence`.
//! Always exits 0. An absent cursor is idle; a *present* invalid cursor is
//! reported as `state: invalid` plus the reason. [`facts`] is shared with
//! `dispatch`.

use std::path::Path;

use serde_json::Value;

use crate::cmd::Outcome;
use crate::cursor::read_cursor;
use crate::machine::Machine;
use crate::orders::orders_text;
use crate::paths::FlowPaths;

const EVIDENCE_PREFIX: &str = ".vibe/run/flow/evidence/";
const WALK_LIMIT: usize = 5000;

/// The resolved facts for a valid cursor.
#[derive(Debug, Clone)]
pub struct Facts {
    pub state: String,
    pub feature: String,
    pub next: Vec<String>,
    pub delegate: String,
    pub tier: String,
    pub artifact: String,
    pub evidence: String,
    pub orders: String,
    pub writes: Vec<String>,
}

/// `<feature>` is the only interpolation; no feature leaves it in place.
pub fn interpolate(text: &str, feature: Option<&str>) -> String {
    match feature {
        Some(feature) => text.replace("<feature>", feature),
        None => text.to_string(),
    }
}

/// The model tier an orders block names: the first `(haiku|sonnet|opus` token.
pub fn tier_of(orders: &str) -> &'static str {
    let bytes = orders.as_bytes();
    for (index, _) in orders.match_indices('(') {
        let rest = &orders[index + 1..];
        for tier in ["haiku", "sonnet", "opus"] {
            if rest.starts_with(tier) {
                let after = bytes.get(index + 1 + tier.len()).copied();
                let word = after.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_');
                if !word {
                    return tier;
                }
            }
        }
    }
    "none"
}

#[derive(Clone, Copy)]
enum Tok {
    Lit(char),
    One,
    Star,
    Deep,
    DeepSlash,
}

fn glob_tokens(pattern: &str) -> Vec<Tok> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '*' if chars.get(i + 1) == Some(&'*') => {
                i += 1;
                if chars.get(i + 1) == Some(&'/') {
                    i += 1;
                    out.push(Tok::DeepSlash);
                } else {
                    out.push(Tok::Deep);
                }
            }
            '*' => out.push(Tok::Star),
            '?' => out.push(Tok::One),
            ch => out.push(Tok::Lit(ch)),
        }
        i += 1;
    }
    out
}

fn glob_here(tokens: &[Tok], text: &[char]) -> bool {
    let Some((first, rest)) = tokens.split_first() else {
        return text.is_empty();
    };
    match first {
        Tok::Lit(ch) => text.first() == Some(ch) && glob_here(rest, &text[1..]),
        Tok::One => text.first().is_some_and(|c| *c != '/') && glob_here(rest, &text[1..]),
        Tok::Star => {
            let run = text.iter().take_while(|c| **c != '/').count();
            (0..=run).any(|n| glob_here(rest, &text[n..]))
        }
        Tok::Deep => (0..=text.len()).any(|n| glob_here(rest, &text[n..])),
        Tok::DeepSlash => {
            if glob_here(rest, text) {
                return true;
            }
            text.iter()
                .enumerate()
                .filter(|(_, c)| **c == '/')
                .any(|(n, _)| glob_here(rest, &text[n + 1..]))
        }
    }
}

fn glob_matches(pattern: &str, path: &str) -> bool {
    let text: Vec<char> = path.chars().collect();
    glob_here(&glob_tokens(pattern), &text)
}

fn walk(dir: &Path, rel: &str, visit: &dyn Fn(&str) -> bool, budget: &mut usize) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "node_modules" {
            continue;
        }
        let child = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if visit(&child) {
            return true;
        }
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_dir && walk(&dir.join(&name), &child, visit, budget) {
            return true;
        }
    }
    false
}

fn artifact_present(root: &Path, pattern: &str) -> bool {
    let clean = pattern.split('#').next().unwrap_or("");
    if !clean.contains(['*', '?']) {
        return root.join(clean).exists();
    }
    let fixed: Vec<&str> = clean
        .split('/')
        .take_while(|segment| !segment.contains(['*', '?']))
        .collect();
    let base = fixed.join("/");
    let stripped = clean.strip_suffix("/**").unwrap_or(clean);
    let prefix = format!("{stripped}/");
    let visit = |rel: &str| {
        glob_matches(clean, rel) || (stripped != clean && rel.starts_with(prefix.as_str()))
    };
    let mut budget = WALK_LIMIT;
    walk(&root.join(&base), &base, &visit, &mut budget)
}

/// The first `.vibe/run/flow/evidence/<name>.md` path an orders block names.
fn receipt_in(orders: &str) -> Option<String> {
    for (start, _) in orders.match_indices(EVIDENCE_PREFIX) {
        let tail = &orders[start + EVIDENCE_PREFIX.len()..];
        let run_len = tail
            .find(|c: char| c.is_whitespace() || c == ')')
            .unwrap_or(tail.len());
        let run = &tail[..run_len];
        if let Some(at) = run.rfind(".md")
            && at >= 1
        {
            return Some(format!("{EVIDENCE_PREFIX}{}", &run[..at + 3]));
        }
    }
    None
}

fn front_matter_verdict(text: &str) -> Option<String> {
    let body = text
        .strip_prefix("---\r\n")
        .or_else(|| text.strip_prefix("---\n"))?;
    let end = body.find("\n---")?;
    let group = body[..end].strip_suffix('\r').unwrap_or(&body[..end]);
    let mut offset = 0;
    for line in group.split('\n') {
        if line.starts_with("verdict:") {
            let after = &group[offset + "verdict:".len()..];
            let value: String = after
                .trim_start()
                .chars()
                .take_while(|c| !c.is_whitespace())
                .collect();
            if !value.is_empty() {
                return Some(value);
            }
        }
        offset += line.len() + 1;
    }
    None
}

fn receipt_verdict(paths: &FlowPaths, receipt: &str) -> String {
    let name = Path::new(receipt)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let candidates = [
        paths.root().join(receipt),
        paths.data_dir().join("evidence").join(name),
    ];
    for file in candidates {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        if let Some(verdict) = front_matter_verdict(&text) {
            return verdict;
        }
    }
    "none".to_string()
}

fn strings(entry: Option<&Value>, key: &str) -> Vec<String> {
    entry
        .and_then(|state| state.get(key))
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The facts for the resolved cursor, or the reason a present cursor is invalid.
pub fn facts(paths: &FlowPaths) -> Result<Facts, String> {
    let cursor = read_cursor(paths)?;
    let state = cursor.state.clone();
    let feature = cursor
        .feature
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    let machine = Machine::load(paths.data_dir()).ok();
    let entry = machine
        .as_ref()
        .and_then(|machine| machine.state_of(&state));
    let orders = orders_text(paths, &state, &cursor.feature);
    let delegates = strings(entry, "delegates");
    let writes = strings(entry, "writes");
    let next = strings(entry, "next");

    let artifact = match writes.first() {
        None => "n/a".to_string(),
        Some(first) => {
            let pattern = interpolate(first, feature.as_deref());
            if artifact_present(paths.root(), &pattern) {
                "present".to_string()
            } else {
                "absent".to_string()
            }
        }
    };
    let evidence = receipt_in(&orders).map_or_else(
        || "none".to_string(),
        |receipt| receipt_verdict(paths, &receipt),
    );
    Ok(Facts {
        state,
        feature: feature.unwrap_or_else(|| "none".to_string()),
        next,
        delegate: delegates
            .first()
            .cloned()
            .unwrap_or_else(|| "none".to_string()),
        tier: tier_of(&orders).to_string(),
        artifact,
        evidence,
        orders,
        writes,
    })
}

/// `status`: always exits 0.
pub fn run(paths: &FlowPaths) -> Outcome {
    let stdout = match facts(paths) {
        Err(reason) => format!("state: invalid\nreason: {reason}\n"),
        Ok(facts) => {
            let next = if facts.next.is_empty() {
                "none".to_string()
            } else {
                facts.next.join(",")
            };
            format!(
                "state: {}\nfeature: {}\nnext: {next}\ndelegate: {}\ntier: {}\nartifact: {}\nevidence: {}\n",
                facts.state,
                facts.feature,
                facts.delegate,
                facts.tier,
                facts.artifact,
                facts.evidence
            )
        }
    };
    Outcome::new(0, stdout, String::new())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::{front_matter_verdict, glob_matches, receipt_in, tier_of};

    #[test]
    fn tier_reads_the_first_model_token_on_a_word_boundary() {
        assert_eq!(tier_of("delegate x (sonnet) + TDD"), "sonnet");
        assert_eq!(tier_of("a (opus, hard) b"), "opus");
        assert_eq!(tier_of("a (sonnetish) b"), "none");
        assert_eq!(tier_of("no tier"), "none");
    }

    #[test]
    fn glob_star_stays_in_a_segment_and_double_star_crosses() {
        assert!(glob_matches(
            "docs/s/*-w-design.md",
            "docs/s/2026-w-design.md"
        ));
        assert!(!glob_matches(
            "docs/s/*-w-design.md",
            "docs/s/x/2026-w-design.md"
        ));
        assert!(glob_matches(".agents/**", ".agents/flow"));
        assert!(glob_matches("src/**", "src/a/b.rs"));
        assert!(glob_matches("a/**/b", "a/b"));
        assert!(glob_matches("a/**/b", "a/x/y/b"));
    }

    #[test]
    fn receipt_path_stops_at_the_last_md_in_the_run() {
        let orders = "write (.vibe/run/flow/evidence/feature-x.md), then";
        assert_eq!(
            receipt_in(orders).as_deref(),
            Some(".vibe/run/flow/evidence/feature-x.md")
        );
        assert_eq!(receipt_in("no receipt"), None);
    }

    #[test]
    fn verdict_comes_from_the_front_matter_only() {
        assert_eq!(
            front_matter_verdict("---\nverdict: gaps_found\n---\nbody\n").as_deref(),
            Some("gaps_found")
        );
        assert_eq!(front_matter_verdict("verdict: x\n"), None);
        assert_eq!(front_matter_verdict("---\nother: 1\n---\n"), None);
    }
}
