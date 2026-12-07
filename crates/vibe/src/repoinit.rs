//! Repository init for `vibe install --local`: the managed `AGENTS.md` block, the seeded flow
//! cursor and the `.gitignore` lines. Every step only adds what is absent and never rewrites
//! what the user owns: text outside the markers, a live cursor, other ignore rules.
use std::fs;
use std::path::{Path, PathBuf};

use crate::localstate::{Kind, LocalState, Record};
use crate::paths::{Harness, Paths};
use crate::plan::{Note, PlanItem, Projection, guard_target};
use vibe_spec::{SPEC_LESS, SPEC_MODE_KEY};

/// The AGENTS.md template the managed block comes from.
const TEMPLATE: &str = include_str!("../../../flow/reference/templates/AGENTS.md");
/// The block markers, matched as whole lines (the grammar `merge-agents.sh` used).
pub const START: &str = "<!-- vibe:instructions:start -->";
/// The end marker of the block.
pub const END: &str = "<!-- vibe:instructions:end -->";
/// The title the template puts above the block.
const TITLE: &str = "# AGENTS.md \u{2014} vibe Engineering Guide";
/// The comment above the ignore lines. Everything the harness writes at repository scope lives
/// under `.vibe/run/`, so one directory line hides it all. That directory ignore also hides any
/// future file put there: a file that must be committed can never live under `.vibe/run/` without
/// an explicit `!` re-include below it.
const IGNORE_COMMENT: &str = "# vibe runtime state (not memory): .vibe/run/ is never committed; anything committable there needs an explicit ! re-include";
/// The runtime paths this repository's own `.gitignore` carries. Deliberately one directory, and
/// never `.vibe/` itself: that holds committed config (`.vibe/spec.json`, `.vibe/flow.json`,
/// `.vibe/instruct.json`, `.vibe/blocks/`, `.vibe/providers/` — see
/// `docs/spec/platform/file-layout.md`), so a blanket `.vibe/` line would make it uncommittable.
/// A repository installed before the layout move keeps its four per-file lines; they are harmless
/// and uninstall still removes exactly what its record lists, so nothing is deleted here.
const IGNORE_LINES: [&str; 1] = [".vibe/run/"];
/// The flow cursor of a repository.
pub const CURSOR: &str = ".vibe/run/flow/state.json";
/// Where earlier layouts kept the cursor; a live cursor there must not be shadowed.
const LEGACY_CURSORS: [&str; 2] = [".agents/skills/vibe/state.json", ".agents/flow/state.json"];
/// What setup says instead of asking for a spec root.
const SPEC_LESS_NOTE: &str = "spec-less: no spec root — setup and quick flows work; run `vibe spec init` when you want strategy or feature";
/// An idle cursor, as `vibe flow state get` reads an absent one.
const IDLE_CURSOR: &str = "{\n  \"flow\": \"idle\",\n  \"phase\": \"idle\",\n  \"feature\": null,\n  \"updated\": null\n}\n";

/// What the init plans and the records that go with it.
#[derive(Default)]
pub struct Init {
    /// The writes.
    pub proj: Projection,
    /// The records to keep once each one holds on disk, see [`holds`].
    pub expect: Vec<Record>,
}

/// A byte range.
type Span = (usize, usize);

/// The byte range of the marked region (both marker lines, with their line breaks).
/// `Ok(None)` when neither marker line exists; one marker alone or reversed markers are errors.
pub fn region(text: &str, start: &str, end: &str) -> Result<Option<(usize, usize)>, String> {
    let mut offset = 0;
    let (mut s, mut e): (Option<Span>, Option<Span>) = (None, None);
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        let span = (offset, offset + line.len());
        if bare == start && s.is_none() {
            s = Some(span);
        } else if bare == end && e.is_none() {
            e = Some(span);
        }
        offset += line.len();
    }
    match (s, e) {
        (None, None) => Ok(None),
        (Some(s), Some(e)) if s.0 < e.0 => Ok(Some((s.0, e.1))),
        (Some(_), Some(_)) => Err("reversed markers".to_string()),
        _ => Err("only one marker".to_string()),
    }
}

/// The template's block, both marker lines included, ending in a newline.
fn template_block() -> Option<&'static str> {
    let (a, b) = region(TEMPLATE, START, END).ok().flatten()?;
    Some(&TEMPLATE[a..b])
}

fn refused(path: &Path, why: &str) -> Projection {
    Projection::refused(Note::Refused(format!(
        "{}: {why} \u{2014} fix by hand; not written",
        path.display()
    )))
}

fn write_item(path: PathBuf, rel: &str, bytes: String) -> PlanItem {
    PlanItem::FileWrite {
        harness: Harness::Claude,
        show: rel.to_string(),
        path,
        bytes: bytes.into_bytes(),
    }
}

fn agents_block(paths: &Paths, repo: &Path, out: &mut Init) {
    let path = repo.join("AGENTS.md");
    let Some(template) = template_block() else {
        out.proj.notes.push(Note::Refused(
            "AGENTS.md: the shipped template has no vibe:instructions block".to_string(),
        ));
        return;
    };
    // The template cannot know a repository's mode; the managed block can. Without a root,
    // say so where the agent reads it, and keep the line out of a spec-rooted install.
    let block = if vibe_spec::is_spec_less(repo) {
        template.replace(
            "A flow-only install has no spec tree.",
            "A flow-only install has no spec tree. No spec root is a supported spec-less mode: setup and quick run, strategy and feature need `vibe spec init`.",
        )
    } else {
        template.to_string()
    };
    let current = match guard_target(paths, &path) {
        Ok(c) => c,
        Err(n) => {
            out.proj.notes.push(n);
            return;
        }
    };
    let (next, created) = match &current {
        None => (format!("{TITLE}\n\n{block}"), true),
        Some(text) => match region(text, START, END) {
            Err(why) => {
                out.proj.merge(refused(&path, &why));
                return;
            }
            Ok(Some((a, b))) => (format!("{}{block}{}", &text[..a], &text[b..]), false),
            Ok(None) => {
                let mut t = text.clone();
                if !t.is_empty() && !t.ends_with('\n') {
                    t.push('\n');
                }
                if !t.is_empty() {
                    t.push('\n');
                }
                t.push_str(&block);
                out.proj.notes.push(Note::Info(
                    "AGENTS.md has no vibe block \u{2014} appended it; your own text is untouched"
                        .to_string(),
                ));
                (t, false)
            }
        },
    };
    if current.as_deref() != Some(next.as_str()) {
        out.proj.items.push(write_item(path, "AGENTS.md", next));
    }
    out.expect.push(Record::block("AGENTS.md", created));
}

fn has_line(text: &str, line: &str) -> bool {
    text.lines().any(|l| l.trim_end_matches('\r') == line)
}

fn gitignore(paths: &Paths, repo: &Path, out: &mut Init) {
    let path = repo.join(".gitignore");
    let current = match guard_target(paths, &path) {
        Ok(c) => c,
        Err(n) => {
            out.proj.notes.push(n);
            return;
        }
    };
    let text = current.clone().unwrap_or_default();
    let missing: Vec<&str> = IGNORE_LINES
        .into_iter()
        .filter(|l| !has_line(&text, l))
        .collect();
    if missing.is_empty() {
        return;
    }
    let mut added: Vec<String> = Vec::new();
    if !has_line(&text, IGNORE_COMMENT) {
        added.push(IGNORE_COMMENT.to_string());
    }
    added.extend(missing.iter().map(|l| (*l).to_string()));
    let mut next = text.clone();
    if !next.is_empty() && !next.ends_with('\n') {
        next.push('\n');
    }
    if next.lines().last().is_some_and(|l| !l.trim().is_empty()) {
        next.push('\n');
    }
    for l in &added {
        next.push_str(l);
        next.push('\n');
    }
    out.proj.items.push(write_item(path, ".gitignore", next));
    out.expect
        .push(Record::lines(".gitignore", added, current.is_none()));
}

fn absent(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

fn cursor(repo: &Path, out: &mut Init) {
    let path = repo.join(CURSOR);
    if !LEGACY_CURSORS.iter().all(|l| absent(&repo.join(l))) {
        return;
    }
    if absent(&path) {
        out.proj
            .items
            .push(write_item(path, CURSOR, IDLE_CURSOR.to_string()));
        out.expect.push(Record::cursor(CURSOR));
    }
}

/// Records spec-less mode in `.vibe/spec.json` when discovery finds no root. A root, a
/// config naming a missing one, or malformed config leaves the file alone: setup never
/// guesses a mode over a broken setting, and it never creates a spec root.
fn spec_mode(paths: &Paths, repo: &Path, out: &mut Init) {
    let env = std::env::var_os("VIBE_SPEC_ROOT");
    match vibe_spec::discover_root(repo, None, env.as_deref()) {
        Ok(_) => return,
        Err(vibe_spec::RootMiss::NotFound) => {}
        Err(miss) => {
            out.proj.notes.push(Note::Refused(format!(
                "{}: {} — spec-less mode not recorded",
                repo.display(),
                miss.message()
            )));
            return;
        }
    }
    let path = repo.join(".vibe").join("spec.json");
    let current = match guard_target(paths, &path) {
        Ok(current) => current,
        Err(note) => {
            out.proj.notes.push(note);
            return;
        }
    };
    let (next, created) = match current {
        None => (
            format!("{{\n  \"{SPEC_MODE_KEY}\": \"{SPEC_LESS}\"\n}}\n"),
            true,
        ),
        Some(text) => {
            let Ok(serde_json::Value::Object(mut map)) = serde_json::from_str(&text) else {
                out.proj.notes.push(Note::Refused(format!(
                    "{}: not a JSON object — spec-less mode not recorded; fix the file by hand",
                    path.display()
                )));
                return;
            };
            if map.get(SPEC_MODE_KEY).and_then(serde_json::Value::as_str) == Some(SPEC_LESS) {
                out.proj.notes.push(Note::Info(SPEC_LESS_NOTE.to_string()));
                return;
            }
            map.insert(
                SPEC_MODE_KEY.to_string(),
                serde_json::Value::String(SPEC_LESS.to_string()),
            );
            let mut next =
                serde_json::to_string_pretty(&serde_json::Value::Object(map)).unwrap_or_default();
            next.push('\n');
            (next, false)
        }
    };
    out.proj
        .items
        .push(write_item(path, ".vibe/spec.json", next));
    out.expect.push(Record::spec_mode(created));
    out.proj.notes.push(Note::Info(SPEC_LESS_NOTE.to_string()));
}

/// Plans the repository init of `repo`. Nothing is planned for a step whose target already
/// holds its result, so a second run is empty.
pub fn plan(paths: &Paths, repo: &Path) -> Init {
    let mut out = Init::default();
    agents_block(paths, repo, &mut out);
    cursor(repo, &mut out);
    gitignore(paths, repo, &mut out);
    spec_mode(paths, repo, &mut out);
    out
}

fn read(path: &Path) -> Option<String> {
    fs::read(path).ok().and_then(|b| String::from_utf8(b).ok())
}

/// True when the repository-owned `record` holds on disk now.
pub fn holds(repo: &Path, record: &Record) -> bool {
    let Some(rel) = &record.path else {
        return false;
    };
    let path = repo.join(rel);
    match record.kind {
        Kind::Block => read(&path).is_some_and(|t| matches!(region(&t, START, END), Ok(Some(_)))),
        Kind::Lines => read(&path).is_some_and(|t| record.lines.iter().all(|l| has_line(&t, l))),
        Kind::Cursor => fs::symlink_metadata(&path).is_ok(),
        Kind::SpecMode => read(&path).is_some_and(|t| {
            serde_json::from_str::<serde_json::Value>(&t)
                .ok()
                .and_then(|v| {
                    v.get(SPEC_MODE_KEY)
                        .and_then(serde_json::Value::as_str)
                        .map(|m| m == SPEC_LESS)
                })
                .unwrap_or(false)
        }),
        Kind::Setting => match (&record.pointer, &record.value) {
            (Some(ptr), Some(value)) => crate::adapters::claude::current_setting(&path, ptr)
                .is_ok_and(|v| v.as_ref() == Some(value)),
            _ => false,
        },
        _ => false,
    }
}

/// Removes the first line equal to `line`; the rest of `text` is untouched.
fn drop_line(text: &str, line: &str) -> String {
    let mut done = false;
    text.split_inclusive('\n')
        .filter(|l| {
            let hit = !done && l.trim_end_matches(['\n', '\r']) == line;
            done |= hit;
            !hit
        })
        .collect()
}

/// Removes vibe's own title line (and the blank line after it) from a file vibe created.
fn drop_title(text: &str) -> String {
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    if let Some(at) = lines
        .iter()
        .position(|l| l.trim_end_matches(['\n', '\r']) == TITLE)
    {
        lines.remove(at);
        if lines.get(at).is_some_and(|l| l.trim().is_empty()) {
            lines.remove(at);
        }
    }
    lines.concat()
}

fn removal_or_write(path: PathBuf, rel: &str, next: String, gone: bool) -> PlanItem {
    if gone {
        PlanItem::FileRemove {
            harness: Harness::Claude,
            show: rel.to_string(),
            path,
        }
    } else {
        write_item(path, rel, next)
    }
}

/// Plans the reversal of the repository-owned records of `state`: the managed block, the
/// ignore lines vibe added. The cursor is reported and kept.
pub fn plan_uninstall(paths: &Paths, repo: &Path, state: &LocalState) -> Projection {
    let mut p = Projection::default();
    for rec in &state.records {
        let Some(rel) = &rec.path else { continue };
        let path = repo.join(rel);
        match rec.kind {
            Kind::Cursor => {
                if fs::symlink_metadata(&path).is_ok() {
                    p.notes.push(Note::Kept(format!(
                        "{rel} (the flow cursor is yours; not removed)"
                    )));
                }
            }
            Kind::Block => {
                let text = match guard_target(paths, &path) {
                    Ok(Some(t)) => t,
                    Ok(None) => continue,
                    Err(n) => {
                        p.notes.push(n);
                        continue;
                    }
                };
                let (a, b) = match region(&text, START, END) {
                    Ok(Some(r)) => r,
                    Ok(None) => continue,
                    Err(why) => {
                        p.merge(refused(&path, &why));
                        continue;
                    }
                };
                let mut head = text[..a].to_string();
                if head.ends_with("\n\n") {
                    head.pop();
                }
                let mut next = format!("{head}{}", &text[b..]);
                if rec.created {
                    next = drop_title(&next);
                }
                let gone = rec.created && next.trim().is_empty();
                p.items.push(removal_or_write(path, rel, next, gone));
            }
            Kind::Lines => {
                let text = match guard_target(paths, &path) {
                    Ok(Some(t)) => t,
                    Ok(None) => continue,
                    Err(n) => {
                        p.notes.push(n);
                        continue;
                    }
                };
                let mut next = text.clone();
                for l in &rec.lines {
                    next = drop_line(&next, l);
                }
                if next == text {
                    continue;
                }
                while next.ends_with("\n\n") {
                    next.pop();
                }
                let gone = rec.created && next.trim().is_empty();
                p.items.push(removal_or_write(path, rel, next, gone));
            }
            Kind::SpecMode => {
                let text = match guard_target(paths, &path) {
                    Ok(Some(t)) => t,
                    Ok(None) => continue,
                    Err(n) => {
                        p.notes.push(n);
                        continue;
                    }
                };
                let Ok(serde_json::Value::Object(mut map)) = serde_json::from_str(&text) else {
                    p.notes.push(Note::Kept(format!(
                        "{rel} (not a JSON object; the recorded mode was not removed)"
                    )));
                    continue;
                };
                if map.remove(SPEC_MODE_KEY).is_none() {
                    continue;
                }
                if map.is_empty() && rec.created {
                    p.items.push(PlanItem::FileRemove {
                        harness: Harness::Claude,
                        show: rel.to_string(),
                        path,
                    });
                } else {
                    let mut next = serde_json::to_string_pretty(&serde_json::Value::Object(map))
                        .unwrap_or_default();
                    next.push('\n');
                    p.items.push(write_item(path, rel, next));
                }
            }
            _ => {}
        }
    }
    p
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn the_template_carries_one_block() {
        let block = template_block().unwrap();
        assert!(block.starts_with(START) && block.ends_with(&format!("{END}\n")));
    }

    #[test]
    fn region_refuses_reversed_and_single_markers() {
        assert_eq!(region("a\nb\n", START, END), Ok(None));
        assert!(region(&format!("{END}\n{START}\n"), START, END).is_err());
        assert!(region(&format!("x\n{START}\n"), START, END).is_err());
        let ok = format!("pre\n{START}\nbody\n{END}\npost\n");
        let (a, b) = region(&ok, START, END).unwrap().unwrap();
        assert_eq!(&ok[a..b], format!("{START}\nbody\n{END}\n"));
    }

    #[test]
    fn the_template_carries_the_gate_rules() {
        let block = template_block().unwrap();
        for rule in [
            "plan approved: yes|no",
            "at most 3 files, no unknowns, no interface/schema/contract change",
            "a literal reply from the user naming the gate",
            "No spec root (`vibe-spec root` exits 3): ask first, never create one",
        ] {
            assert!(
                block.contains(rule),
                "template is missing the gate rule: {rule}"
            );
        }
    }

    /// The repo's own managed block is the template's, byte for byte: the dogfood
    /// copy cannot drift from what an install writes.
    #[test]
    fn the_repo_block_matches_the_template() {
        let repo = include_str!("../../../AGENTS.md");
        let (a, b) = region(repo, START, END).unwrap().unwrap();
        assert_eq!(&repo[a..b], template_block().unwrap());
    }

    /// The user-scope template states the same rules, reflowed for its indented
    /// list. Flattened whitespace is compared so the wrapping is free to change.
    #[test]
    fn the_global_template_carries_the_gate_rules() {
        let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let global = flat(include_str!(
            "../../../flow/reference/templates/agents-global.md"
        ));
        for rule in [
            "plan approved: yes|no",
            "at most 3 files, no unknowns, no interface/schema/contract change",
            "Pass `--confirm` or the literal `confirm` only after such a reply",
            "vibe flow policy decide <path>",
            "No spec root (`vibe-spec root` exits 3): ask the user before writing",
        ] {
            assert!(
                global.contains(rule),
                "global template is missing the gate rule: {rule}"
            );
        }
    }

    #[test]
    fn drop_line_removes_one_exact_line() {
        assert_eq!(drop_line("a\nb\na\n", "a"), "b\na\n");
        assert_eq!(drop_line("ab\n", "a"), "ab\n");
    }
}
