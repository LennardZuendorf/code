//! Migration of a repository that the old bash `install.sh` wired.
//!
//! The ownership record of that installer is `.vibe/install-manifest.json`:
//! `{"version":1,"actions":[{"host","kind","path","target"?}]}` with repository-relative paths
//! and the kinds `file` (a copied file), `symlink` (a link, with its relative target) and `merge`
//! (a hook entry merged into `.claude/settings.json`). Migration removes exactly those actions,
//! and the manifest itself, before the new install runs. Without a manifest nothing is touched:
//! a repository that merely looks like a legacy one (this one commits `.agents/skills/*` links
//! into its own sources) owns those paths itself.
//!
//! Never touched, even when a manifest lists them: the spec root and the flow cursor. A path
//! below a symlink is skipped, so a listed path cannot reach outside the repository.
use std::fs;
use std::path::{Component, Path, PathBuf};

use vibe_core::json::{self, Value};

use crate::paths::Harness;
use crate::plan::{Note, PlanItem};
use crate::repoinit::CURSOR;

/// The manifest of the old installer, relative to the repository.
pub const MANIFEST: &str = ".vibe/install-manifest.json";
/// The settings file the old installer merged its hooks into.
const SETTINGS: &str = ".claude/settings.json";
/// The four hook scripts the old installer wired; a hook group that runs one is its own.
const HOOK_SCRIPTS: [&str; 4] = [
    "session-start-doctrine",
    "user-prompt-submit-inject",
    "pre-tool-use-guard",
    "stop-gate",
];
/// The events those scripts were wired under.
const HOOK_EVENTS: [&str; 4] = ["SessionStart", "UserPromptSubmit", "PreToolUse", "Stop"];
/// Paths a manifest can never make migration touch.
const PROTECTED: [&str; 7] = [
    "docs/spec",
    ".spec", // literal
    CURSOR,
    ".agents/skills/vibe/state.json",
    ".agents/flow/state.json",
    ".vibe/run",
    ".git",
];

struct Action {
    kind: String,
    path: String,
    target: Option<String>,
}

fn read_manifest(repo: &Path) -> Result<Option<Vec<Action>>, String> {
    let path = repo.join(MANIFEST);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
        Ok(m) if !m.is_file() => return Err(format!("{} is not a regular file", path.display())),
        Ok(_) => {}
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let list = root
        .path(&["actions"])
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{}: no \"actions\" list", path.display()))?;
    let mut actions = Vec::new();
    for a in list {
        let get = |k: &str| a.path(&[k]).and_then(Value::as_str).map(str::to_string);
        let (Some(kind), Some(rel)) = (get("kind"), get("path")) else {
            return Err(format!("{}: an action lacks kind or path", path.display()));
        };
        actions.push(Action {
            kind,
            path: rel,
            target: get("target"),
        });
    }
    Ok(Some(actions))
}

/// True when `rel` is one of the protected paths or below one.
fn protected(rel: &Path) -> bool {
    PROTECTED.iter().any(|p| rel.starts_with(p))
}

/// The absolute path of `rel`, or the reason it is not ours to touch.
fn owned_path(repo: &Path, rel: &str) -> Result<Option<PathBuf>, String> {
    let rel_path = Path::new(rel);
    if rel.is_empty()
        || rel_path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(format!("{rel}: not a path inside the repository"));
    }
    if protected(rel_path) {
        return Err(format!(
            "{rel}: protected \u{2014} never removed by migration"
        ));
    }
    let mut at = repo.to_path_buf();
    let parts: Vec<_> = rel_path.components().collect();
    for (i, part) in parts.iter().enumerate() {
        at.push(part);
        match fs::symlink_metadata(&at) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{rel}: {e}")),
            Ok(m) if m.file_type().is_symlink() && i + 1 < parts.len() => {
                return Err(format!("{rel}: below a symlink \u{2014} left alone"));
            }
            Ok(_) => {}
        }
    }
    Ok(Some(at))
}

fn runs_vibe_script(group: &Value) -> bool {
    group
        .path(&["hooks"])
        .and_then(Value::as_array)
        .is_some_and(|hooks| {
            hooks.iter().any(|h| {
                h.path(&["command"])
                    .and_then(Value::as_str)
                    .is_some_and(|c| {
                        HOOK_SCRIPTS
                            .iter()
                            .any(|s| c.contains(&format!(".claude/hooks/{s}.sh")))
                    })
            })
        })
}

/// Strips the old installer's hook groups from `text`; `None` when nothing is left to write
/// (the result is empty) is reported as `Some(None)`, an unchanged document as `None`.
fn strip_hooks(text: &str) -> Result<Option<Option<String>>, String> {
    let mut doc = json::parse(text).map_err(|e| e.to_string())?;
    let before = doc.clone();
    let Some(root) = doc.as_object_mut() else {
        return Err("not a JSON object".to_string());
    };
    if let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) {
        for event in HOOK_EVENTS {
            let Some(groups) = hooks.get_mut(event).and_then(Value::as_array_mut) else {
                continue;
            };
            groups.retain(|g| !runs_vibe_script(g));
            if groups.is_empty() {
                hooks.remove(event);
            }
        }
        if hooks.is_empty() {
            root.remove("hooks");
        }
    }
    if doc == before {
        return Ok(None);
    }
    if doc.as_object().is_some_and(json::Object::is_empty) {
        return Ok(Some(None));
    }
    let mut out = json::to_pretty(&doc);
    if text.ends_with('\n') && !out.ends_with('\n') {
        out.push('\n');
    }
    Ok(Some(Some(out)))
}

fn item_for(
    action: &Action,
    at: PathBuf,
    notes: &mut Vec<Note>,
    retry: &mut bool,
) -> Vec<PlanItem> {
    let rel = &action.path;
    let remove = |path: PathBuf| PlanItem::FileRemove {
        harness: Harness::Claude,
        show: rel.clone(),
        path,
    };
    match action.kind.as_str() {
        "file" => match fs::symlink_metadata(&at) {
            Ok(m) if m.is_file() => vec![remove(at)],
            _ => {
                notes.push(Note::Kept(format!("{rel} (not a regular file)")));
                Vec::new()
            }
        },
        "symlink" => match &action.target {
            Some(target) => vec![PlanItem::LinkRemove {
                path: at,
                target: PathBuf::from(target),
            }],
            None => {
                notes.push(Note::Kept(format!("{rel} (no recorded link target)")));
                Vec::new()
            }
        },
        "merge" if rel == SETTINGS => {
            let text = match fs::read_to_string(&at) {
                Ok(t) => t,
                Err(e) => {
                    *retry = true;
                    notes.push(Note::Kept(format!(
                        "{rel} ({e}); legacy hooks left in place"
                    )));
                    return Vec::new();
                }
            };
            match strip_hooks(&text) {
                Ok(None) => Vec::new(),
                Ok(Some(None)) => vec![remove(at)],
                Ok(Some(Some(bytes))) => vec![PlanItem::FileWrite {
                    harness: Harness::Claude,
                    show: rel.clone(),
                    path: at,
                    bytes: bytes.into_bytes(),
                }],
                Err(e) => {
                    *retry = true;
                    notes.push(Note::Kept(format!(
                        "{rel} ({e}); legacy hooks left in place"
                    )));
                    Vec::new()
                }
            }
        }
        other => {
            notes.push(Note::Kept(format!("{rel} (unknown action kind {other})")));
            Vec::new()
        }
    }
}

/// The removals the legacy manifest of `repo` owns, with the notes for what was kept. Empty
/// when the repository has no manifest.
pub fn plan(repo: &Path) -> (Vec<PlanItem>, Vec<Note>) {
    let mut notes = Vec::new();
    let actions = match read_manifest(repo) {
        Ok(Some(a)) => a,
        Ok(None) => return (Vec::new(), notes),
        Err(e) => {
            notes.push(Note::Refused(format!(
                "legacy manifest unreadable: {e} \u{2014} migration skipped"
            )));
            return (Vec::new(), notes);
        }
    };
    let mut items = Vec::new();
    let mut retry = false;
    for action in &actions {
        match owned_path(repo, &action.path) {
            Ok(Some(at)) => items.extend(item_for(action, at, &mut notes, &mut retry)),
            Ok(None) => {}
            Err(why) => notes.push(Note::Kept(why)),
        }
    }
    // A step that failed for a reason the user can fix stays on the manifest, so a re-run
    // finishes it; the manifest goes only when nothing is left to retry.
    if retry {
        notes.push(Note::Info(
            "legacy manifest kept: fix the file above and run vibe install again".to_string(),
        ));
    } else {
        items.push(PlanItem::FileRemove {
            harness: Harness::Claude,
            show: MANIFEST.to_string(),
            path: repo.join(MANIFEST),
        });
    }
    (items, notes)
}

/// The plan items that remove what the legacy manifest of `repo` owns, and nothing else.
pub fn migrate_legacy(repo: &Path) -> Vec<PlanItem> {
    plan(repo).0
}

/// The paths the removals of `items` take away.
pub fn removed_paths(items: &[PlanItem]) -> Vec<PathBuf> {
    items
        .iter()
        .filter_map(|i| match i {
            PlanItem::FileRemove { path, .. } | PlanItem::LinkRemove { path, .. } => {
                Some(path.clone())
            }
            _ => None,
        })
        .collect()
}

/// Removes the directories a migration emptied, deepest first. A directory that still holds
/// anything stays; the repository root is never removed.
pub fn prune_emptied(repo: &Path, removed: &[PathBuf]) {
    let mut dirs: Vec<PathBuf> = removed
        .iter()
        .filter_map(|p| p.parent())
        .flat_map(|d| {
            d.ancestors()
                .take_while(|a| a.starts_with(repo) && *a != repo)
                .map(Path::to_path_buf)
                .collect::<Vec<_>>()
        })
        .collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.as_os_str().len()));
    dirs.dedup();
    for d in dirs {
        let _ = fs::remove_dir(&d);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn strip_hooks_keeps_user_groups() {
        let text = r#"{"model":"opus","hooks":{"Stop":[{"hooks":[{"type":"command","command":"bash \"$CLAUDE_PROJECT_DIR/.claude/hooks/stop-gate.sh\""}]},{"hooks":[{"type":"command","command":"mine"}]}],"Other":[]}}"#;
        let out = strip_hooks(text).unwrap().unwrap().unwrap();
        assert!(out.contains("\"mine\"") && !out.contains("stop-gate"));
        assert!(out.contains("\"model\""));
    }

    #[test]
    fn strip_hooks_of_a_pure_vibe_file_leaves_nothing() {
        let text =
            r#"{"hooks":{"Stop":[{"hooks":[{"command":"bash x/.claude/hooks/stop-gate.sh"}]}]}}"#;
        assert_eq!(strip_hooks(text).unwrap(), Some(None));
        assert_eq!(strip_hooks(r#"{"model":"x"}"#).unwrap(), None);
    }

    #[test]
    fn protected_paths_are_refused() {
        let repo = Path::new("/nonexistent-repo");
        for rel in [
            "docs/spec/plan.md",
            ".vibe/run/flow/state.json",
            "../x",
            "/etc/passwd",
            ".agents/skills/vibe/state.json",
        ] {
            assert!(owned_path(repo, rel).is_err(), "{rel}");
        }
    }
}
