// vibe-spec: literal-file
#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `vibe task archive`, end to end through the real binary: residue is moved into the main
//! checkout's `docs/spec/archive/<id>/` before the workspace is removed.
mod common;
use std::fs;
use std::path::{Path, PathBuf};

use common::git::{commit_all, git};
use common::ws::{Fx, files_under, put, snapshot, worktrees};

const ID: &str = "login-fix";
const WS_DESIGN: &str = "docs/superpowers/specs/2026-11-29-login-fix-design.md";
const WS_PLAN: &str = "docs/superpowers/plans/2026-11-29-login-fix.md";
const FEATURE: &str = "docs/spec/features/login-fix/spec.md";
const SUPER_PLAN: &str = "docs/superpowers/plans/2026-11-29-login-fix.md";

fn archive_dir(main: &Path) -> PathBuf {
    main.join("docs/spec/archive").join(ID)
}

/// An idle workspace on one repository with flow data; returns (fx, main checkout).
fn idle_workspace(name: &str) -> (Fx, PathBuf) {
    let fx = Fx::new(name);
    let main = fx.registered("api", "api", true);
    fx.start(ID, &["--repo", "api"]);
    (fx, main)
}

/// Adds the golden residue: two workspace-spec files, two worktree files that match the task,
/// and one worktree file that does not (it is not residue).
fn add_residue(fx: &Fx) {
    let ws = fx.ws(ID);
    put(&ws.join("spec").join(WS_DESIGN), "# design\n");
    put(&ws.join("spec").join(WS_PLAN), "- [ ] step\n");
    let api = ws.join("api");
    put(&api.join(FEATURE), "# feature\n");
    put(&api.join(SUPER_PLAN), "# local plan\n");
    put(&api.join("src/other.rs"), "fn other() {}\n");
}

#[test]
fn residue_golden() {
    let (fx, main) = idle_workspace("ta-golden");
    add_residue(&fx);
    let ws = fx.ws(ID);

    // Floor control: the fixture really holds residue, counted independently of the command.
    let ws_files: Vec<String> = files_under(&ws.join("spec"))
        .into_iter()
        .filter(|f| !f.ends_with(".gitkeep"))
        .collect();
    assert_eq!(ws_files.len(), 2, "{ws_files:?}");
    assert!(ws.join("api").join(FEATURE).is_file() && ws.join("api").join(SUPER_PLAN).is_file());

    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let text = out.text();
    assert!(text.starts_with("archived 4 files\n"), "{text}");
    assert!(
        text.trim_end().ends_with(&format!("removed {ID}")),
        "{text}"
    );

    let dest = archive_dir(&main);
    assert_eq!(
        fs::read_to_string(dest.join("workspace-spec").join(WS_DESIGN)).unwrap(),
        "# design\n"
    );
    assert_eq!(
        fs::read_to_string(dest.join("workspace-spec").join(WS_PLAN)).unwrap(),
        "- [ ] step\n"
    );
    assert_eq!(
        fs::read_to_string(dest.join(FEATURE)).unwrap(),
        "# feature\n"
    );
    assert_eq!(
        fs::read_to_string(dest.join(SUPER_PLAN)).unwrap(),
        "# local plan\n"
    );
    assert_eq!(
        files_under(&dest).len(),
        4,
        "destination count >= before, exactly"
    );

    // The non-residue file is only warned about, then lost with the worktree.
    assert!(
        out.stderr.contains("warn: api has 1 uncommitted files:"),
        "{}",
        out.stderr
    );
    assert!(out.stderr.contains("src/other.rs"), "{}", out.stderr);
    assert!(
        !out.stderr.contains(&format!("vibe task archive {ID}")),
        "nothing left to archive: {}",
        out.stderr
    );
    assert!(!ws.exists());
    assert!(!fx.has_entry(ID));
    assert_eq!(worktrees(&main), vec![main.display().to_string()]);
}

/// An idle workspace on one repository whose spec root is the legacy `.spec/` layout — the
/// layout `vibe-spec` still discovers — so the task spec lives at `.spec/features/<id>/`.
fn idle_dot_spec_workspace(name: &str) -> (Fx, PathBuf) {
    let fx = Fx::new(name);
    let main = fx.registered("api", "api", false);
    fs::rename(main.join("docs/spec"), main.join(".spec")).unwrap();
    let _ = fs::remove_dir(main.join("docs"));
    put(
        &main.join(".spec/features").join(ID).join("spec.md"),
        "# feature\n",
    );
    commit_all(&main, "legacy spec layout");
    fx.start(ID, &["--repo", "api"]);
    (fx, main)
}

/// Issue #167: residue checked two hard-coded areas, so a repo on the legacy `.spec/` root had
/// its uncommitted task spec discarded with the worktree ("archived 0 files", exit 0).
#[test]
fn uncommitted_dot_spec_task_edits_are_rescued_not_discarded() {
    let (fx, main) = idle_dot_spec_workspace("ta-dot-spec");
    let api = fx.ws(ID).join("api");
    let edited = api.join(".spec/features").join(ID).join("spec.md");
    put(&edited, "# the edit that must survive\n");

    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.text().starts_with("archived 1 files\n"),
        "the task spec is residue whatever the spec root is: {}",
        out.text()
    );
    let dest = archive_dir(&main)
        .join(".spec/features")
        .join(ID)
        .join("spec.md");
    assert_eq!(
        fs::read_to_string(&dest).unwrap(),
        "# the edit that must survive\n"
    );
    assert!(!fx.ws(ID).exists());
    assert!(!fx.has_entry(ID));
}

/// The same hole on the ignored path: `git ls-files` was asked about `docs/spec` only, so an
/// ignored `.spec/` file was never even listed.
#[test]
fn ignored_dot_spec_task_files_are_rescued() {
    let (fx, main) = idle_dot_spec_workspace("ta-dot-spec-ignored");
    let api = fx.ws(ID).join("api");
    put(
        &api.join(".gitignore"),
        ".spec/features/login-fix/\nsecrets.env\n",
    );
    put(
        &api.join(".spec/features").join(ID).join("notes.md"),
        "# notes\n",
    );
    put(&api.join("secrets.env"), "TOKEN=1\n");

    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.text().starts_with("archived 1 files\n"),
        "{}",
        out.text()
    );
    let dest = archive_dir(&main)
        .join(".spec/features")
        .join(ID)
        .join("notes.md");
    assert_eq!(fs::read_to_string(&dest).unwrap(), "# notes\n");
    assert!(
        out.stderr.contains("warn: api has 1 ignored paths:") && out.stderr.contains("secrets.env"),
        "the unrelated ignored file is still named: {}",
        out.stderr
    );
    assert!(!fx.ws(ID).exists());
}

/// A `.vibe/spec.json` that cannot be read used to be swallowed (`if let Ok`), so the archive
/// guessed "no spec root" and removed the worktree. It now refuses before anything moves.
#[test]
fn a_broken_spec_config_refuses_before_the_worktree_is_removed() {
    let (fx, _main) = idle_dot_spec_workspace("ta-dot-spec-broken");
    let api = fx.ws(ID).join("api");
    put(&api.join(".vibe/spec.json"), "{\"root\":\n");
    let before = snapshot(&api);

    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(out.stderr.contains(".vibe/spec.json"), "{}", out.stderr);
    assert!(out.stderr.contains("not JSON"), "{}", out.stderr);
    assert_eq!(snapshot(&api), before, "nothing moved");
    assert!(fx.ws(ID).exists());
    assert!(fx.has_entry(ID));
}

#[test]
fn zero_residue_archives_cleanly() {
    let (fx, main) = idle_workspace("ta-zero");
    let ws = fx.ws(ID);
    // The seeded `.gitkeep` files are not residue.
    assert!(ws.join("spec/docs/superpowers/specs/.gitkeep").is_file());

    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(out.text(), format!("archived 0 files\nremoved {ID}\n"));
    assert_eq!(out.stderr, "");
    assert!(!ws.exists());
    assert!(!fx.has_entry(ID));
    assert!(
        !main.join("docs/spec/archive").exists(),
        "no empty archive folder is created"
    );
}

#[test]
fn committed_features_edit_is_not_duplicated() {
    let (fx, main) = idle_workspace("ta-committed");
    let ws = fx.ws(ID);
    let api = ws.join("api");
    put(&api.join(FEATURE), "# committed\n");
    commit_all(&api, "add feature spec");
    // One uncommitted file keeps the archive non-trivial.
    put(&api.join(SUPER_PLAN), "# local plan\n");

    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.text().starts_with("archived 1 files\n"),
        "{}",
        out.text()
    );
    let dest = archive_dir(&main);
    assert_eq!(files_under(&dest), vec![SUPER_PLAN.to_string()]);
    assert!(
        git(&main, &["show", &format!("task/{ID}:{FEATURE}")]).contains("# committed"),
        "the committed edit stays on the branch"
    );
}

#[test]
fn modified_tracked_features_file_is_archived_with_its_edit() {
    let (fx, main) = idle_workspace("ta-modified");
    let api = fx.ws(ID).join("api");
    put(&api.join(FEATURE), "# committed\n");
    commit_all(&api, "add feature spec");
    fs::write(api.join(FEATURE), "# committed\n# edited\n").unwrap();

    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.text().starts_with("archived 1 files\n"),
        "{}",
        out.text()
    );
    assert_eq!(
        fs::read_to_string(archive_dir(&main).join(FEATURE)).unwrap(),
        "# committed\n# edited\n"
    );
    assert!(!fx.ws(ID).exists());
}

#[test]
fn midflow_refusal_inherited() {
    let fx = Fx::new("ta-midflow");
    let main = fx.registered("api", "api", true);
    fx.start(ID, &["--repo", "api", "--brief", "fix the login"]);
    add_residue(&fx);
    let ws = fx.ws(ID);
    let before = snapshot(&ws);

    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(out.code, 1);
    assert_eq!(
        out.stderr,
        format!(
            "vibe: refused: {ID} is mid-flow (feature.design) — finish with compound or run: vibe flow --root {} state set idle\n",
            ws.display()
        )
    );
    assert_eq!(out.text(), "");
    assert_eq!(snapshot(&ws), before, "nothing moved, nothing deleted");
    assert!(!main.join("docs/spec/archive").exists());
    assert!(fx.has_entry(ID));
}

#[test]
fn destination_collision_changes_nothing() {
    let (fx, main) = idle_workspace("ta-collision");
    add_residue(&fx);
    let ws = fx.ws(ID);
    // An earlier archive already holds one of the destinations.
    let taken = archive_dir(&main).join(FEATURE);
    put(&taken, "# earlier archive\n");
    let before = snapshot(&ws);
    let dest_before = snapshot(&archive_dir(&main));

    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(out.code, 1);
    assert_eq!(out.stderr.lines().count(), 1, "{}", out.stderr);
    assert!(
        out.stderr.contains("already exists") && out.stderr.contains(FEATURE),
        "{}",
        out.stderr
    );
    assert_eq!(snapshot(&ws), before, "the workspace is unchanged");
    assert_eq!(
        snapshot(&archive_dir(&main)),
        dest_before,
        "so is the archive"
    );
    assert_eq!(fs::read_to_string(&taken).unwrap(), "# earlier archive\n");
    assert!(!archive_dir(&main).join("workspace-spec").exists());
    assert!(fx.has_entry(ID));
}

#[test]
fn archive_unknown_id_exits_1() {
    let fx = Fx::new("ta-unknown");
    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", "nope"]);
    assert_eq!(out.code, 1);
    assert_eq!(out.stderr, "vibe: no workspace \"nope\"\n");
}

#[test]
fn workspace_spec_goes_to_the_primary_repo_of_two() {
    let fx = Fx::new("ta-two");
    let api = fx.registered("api", "api", true);
    let web = fx.registered("web", "web", false);
    fx.start(ID, &["--repo", "api", "--repo", "web"]);
    let ws = fx.ws(ID);
    put(&ws.join("spec").join(WS_DESIGN), "# design\n");
    put(&ws.join("web").join(FEATURE), "# web feature\n");

    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.text().starts_with("archived 2 files\n"),
        "{}",
        out.text()
    );
    assert_eq!(
        files_under(&archive_dir(&api)),
        vec![format!("workspace-spec/{WS_DESIGN}")]
    );
    assert_eq!(files_under(&archive_dir(&web)), vec![FEATURE.to_string()]);
    assert!(!ws.exists());
}

#[test]
fn stray_file_refuses_before_anything_moves() {
    let (fx, main) = idle_workspace("ta-stray");
    add_residue(&fx);
    let ws = fx.ws(ID);
    put(&ws.join("notes.txt"), "keep me\n");
    let before = snapshot(&ws);

    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert_eq!(out.stderr.lines().count(), 1, "{}", out.stderr);
    assert!(out.stderr.contains("notes.txt"), "{}", out.stderr);
    assert_eq!(out.text(), "", "no `archived N files` was claimed");
    assert_eq!(
        snapshot(&ws),
        before,
        "the residue was not moved: the workspace is whole"
    );
    assert!(!main.join("docs/spec/archive").exists());
    assert!(fx.has_entry(ID));

    // With the stray file dealt with, the retry archives everything.
    fs::remove_file(ws.join("notes.txt")).unwrap();
    let again = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(again.code, 0, "{}", again.stderr);
    assert!(
        again.text().starts_with("archived 4 files\n"),
        "{}",
        again.text()
    );
    assert_eq!(files_under(&archive_dir(&main)).len(), 4);
}

#[test]
fn symlinked_repo_folder_is_refused_before_any_residue_moves() {
    let (fx, main) = idle_workspace("ta-repo-symlink");
    let ws = fx.ws(ID);
    put(&ws.join("spec").join(WS_DESIGN), "# design\n");
    // The real worktree moves away; a link to it takes its place.
    let moved = fx.base.join("moved-api");
    fs::rename(ws.join("api"), &moved).unwrap();
    put(&moved.join(FEATURE), "# feature\n");
    std::os::unix::fs::symlink(&moved, ws.join("api")).unwrap();
    let before = snapshot(&ws);
    let moved_before = snapshot(&moved);

    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert_eq!(out.stderr.lines().count(), 1, "{}", out.stderr);
    assert!(out.stderr.contains("symlink"), "{}", out.stderr);
    assert_eq!(snapshot(&ws), before, "workspace spec stays");
    assert_eq!(
        snapshot(&moved),
        moved_before,
        "the link target is not read or moved"
    );
    assert!(!main.join("docs/spec/archive").exists());
    assert!(fx.has_entry(ID));
}

#[test]
fn ignored_spec_files_are_residue() {
    let (fx, main) = idle_workspace("ta-ignored");
    let api = fx.ws(ID).join("api");
    put(
        &api.join(".gitignore"),
        "docs/spec/features/login-fix/\ndocs/superpowers/plans/*login-fix*\nsecrets.env\n",
    );
    commit_all(&api, "ignore local spec");
    put(&api.join(FEATURE), "# ignored feature\n");
    put(&api.join(SUPER_PLAN), "# ignored plan\n");
    put(&api.join("secrets.env"), "TOKEN=1\n");

    let out = fx.vibe(&fx.plain_dir(), &["task", "archive", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.text().starts_with("archived 2 files\n"),
        "git will not carry ignored spec files, so archive must: {}",
        out.text()
    );
    let dest = archive_dir(&main);
    assert_eq!(
        fs::read_to_string(dest.join(FEATURE)).unwrap(),
        "# ignored feature\n"
    );
    assert_eq!(
        fs::read_to_string(dest.join(SUPER_PLAN)).unwrap(),
        "# ignored plan\n"
    );
    assert_eq!(
        files_under(&dest).len(),
        2,
        "the unrelated ignored file is not archived"
    );
    assert!(
        out.stderr.contains("warn: api has 1 ignored paths:") && out.stderr.contains("secrets.env"),
        "the unrelated ignored file is named before it is lost: {}",
        out.stderr
    );
    assert!(!fx.ws(ID).exists());
}
