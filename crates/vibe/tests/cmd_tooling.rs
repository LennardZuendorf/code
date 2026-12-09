#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! The tooling manifest end to end: what `vibe install` says about every item, and that
//! `vibe doctor` reads the same verdict on the same machine. See
//! `docs/spec/features/tooling-manifest/`.
mod cmd_support;
mod common;
use std::collections::BTreeMap;
use std::fs;

use cmd_support::*;
use common::{Home, fake_claude, fake_host};

fn assert_ok(out: &common::Out) {
    assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
}

/// The `tooling <id> <status>` rows of a report, keyed by id.
fn tooling_map(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            if words.next() != Some("tooling") {
                return None;
            }
            Some((words.next()?.to_string(), words.next()?.to_string()))
        })
        .collect()
}

/// The whole report line of `id`, when the report carries one.
fn tooling_line<'a>(text: &'a str, id: &str) -> Option<&'a str> {
    text.lines()
        .find(|l| l.starts_with(&format!("tooling {id} ")))
}

/// A home where only Claude is detectable: its configuration directory, a fake CLI, and a
/// toolkit. No codex/droid/opencode directories and no fake codex/droid binaries.
fn claude_home(name: &str) -> (Home, std::path::PathBuf) {
    let home = Home::with_store(name);
    fs::create_dir_all(home.path(".claude")).unwrap();
    fake_claude(&home);
    let kit = toolkit(&home);
    (home, kit)
}

/// The `claude` argv vectors that install a marketplace plugin:
/// `plugin install <id>@<marketplace> ...`.
fn plugin_installs(home: &Home) -> Vec<Vec<String>> {
    home.claude_calls()
        .into_iter()
        .filter(|c| c.len() > 1 && c[0] == "plugin" && c[1] == "install")
        .collect()
}

#[test]
fn claude_only_container_installs_and_reports_every_item() {
    let (home, kit) = claude_home("tooling-claude-only");
    let out = install(&home, &kit, &["--yes"]);
    assert_ok(&out);
    let text = out.text();

    // Every item is reported, in the manifest's order.
    let ids: Vec<&str> = vibe::tooling::ITEMS.iter().map(|i| i.id).collect();
    let reported: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("tooling "))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    assert_eq!(reported, ids, "{text}");

    // superpowers and feature-dev are wanted by Claude and recorded by this install, so the
    // report uses the past tense for them.
    let map = tooling_map(&text);
    assert_eq!(
        map.get("superpowers").map(String::as_str),
        Some("installed"),
        "{text}"
    );
    assert_eq!(
        map.get("feature-dev").map(String::as_str),
        Some("installed"),
        "{text}"
    );
    // Shipped links are deliberately not written inside a cargo target directory, and this
    // test binary runs from `target/debug`: `skipped` is the honest verdict here. An installed
    // `vibe` reports `present` instead.
    assert_eq!(
        map.get("vibe-spec").map(String::as_str),
        Some("skipped"),
        "{text}"
    );
    assert_eq!(
        map.get("vibe-flow").map(String::as_str),
        Some("skipped"),
        "{text}"
    );
    // An on-path item is reported either way; nothing here installs it.
    let jq = tooling_line(&text, "jq").unwrap_or_else(|| panic!("no jq row: {text}"));
    assert!(
        jq.starts_with("tooling jq present") || jq.starts_with("tooling jq missing"),
        "{jq}"
    );

    // Claude's CLI was actually asked for the plugins: `plugin install <id>@<marketplace>`.
    let installs = plugin_installs(&home);
    assert!(
        installs
            .iter()
            .any(|c| c.get(2) == Some(&"superpowers@claude-plugins-official".to_string())),
        "{installs:?}"
    );
    assert!(
        installs
            .iter()
            .any(|c| c.get(2) == Some(&"feature-dev@claude-plugins-official".to_string())),
        "{installs:?}"
    );
}

#[test]
fn absent_harness_tooling_is_not_installed_and_says_so() {
    let home = Home::with_store("tooling-codex-only");
    for dir in [".codex", ".config/opencode"] {
        fs::create_dir_all(home.path(dir)).unwrap();
    }
    fake_host(&home, "codex");
    let kit = toolkit(&home);
    let out = install(&home, &kit, &["--yes"]);
    assert_ok(&out);
    let text = out.text();

    let feature =
        tooling_line(&text, "feature-dev").unwrap_or_else(|| panic!("no feature-dev row: {text}"));
    assert!(
        feature.starts_with("tooling feature-dev not-needed"),
        "{feature}"
    );
    assert!(feature.contains("claude not detected"), "{feature}");

    // Nothing was planned for it on Codex, which never wants it.
    for call in home.host_calls("codex") {
        assert!(
            !call.iter().any(|a| a.contains("feature-dev")),
            "codex ran {call:?}"
        );
    }
}

#[test]
fn doctor_matches_install_per_item() {
    let (home, kit) = claude_home("tooling-agreement");
    let installed = install(&home, &kit, &["--yes"]);
    assert_ok(&installed);
    let from_install: BTreeMap<String, String> = tooling_map(&installed.text())
        .into_iter()
        // `installed` is this run's past tense; doctor, with no run context, reads the same
        // record as `present`. The two name the same fact.
        .map(|(id, status)| {
            let status = if status == "installed" {
                "present".to_string()
            } else {
                status
            };
            (id, status)
        })
        .collect();
    assert!(!from_install.is_empty(), "{}", installed.text());

    let out = home.vibe(&["doctor", "--json"], &[]);
    let doc = vibe_core::json::parse(&out.text())
        .unwrap_or_else(|e| panic!("doctor --json is not JSON ({e}): {}", out.text()));
    let from_doctor: BTreeMap<String, String> = doc
        .path(&["tooling"])
        .and_then(vibe_core::json::Value::as_array)
        .unwrap_or_else(|| panic!("no tooling array: {}", out.text()))
        .iter()
        .map(|row| {
            let id = row.path(&["id"]).and_then(|v| v.as_str()).unwrap();
            let status = row.path(&["status"]).and_then(|v| v.as_str()).unwrap();
            (id.to_string(), status.to_string())
        })
        .collect();
    assert_eq!(from_install, from_doctor, "{}", out.text());
}

#[test]
fn only_limits_the_shipped_links_too() {
    // A copy outside the build directory gets the multicall links beside it, so `--only` can
    // narrow them: `vibe-spec` is linked, `vibe-flow` is not, and the report says why.
    let home = Home::with_store("tooling-only-links");
    fs::create_dir_all(home.path(".claude")).unwrap();
    fake_claude(&home);
    let kit = toolkit(&home);
    let bin = home.path("pkg/vibe");
    common::copy_exec(std::path::Path::new(env!("CARGO_BIN_EXE_vibe")), &bin);
    let out = common::output(
        std::process::Command::new(&bin)
            .args([
                "install",
                "--toolkit",
                kit.to_str().unwrap(),
                "--only=vibe-spec",
                "--yes",
            ])
            .current_dir(&home.dir)
            .env_clear()
            .env("HOME", &home.dir)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", home.path("bin").display()),
            ),
    )
    .map(|o| common::Out {
        code: o.status.code().unwrap_or(-1),
        stdout: o.stdout,
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    })
    .unwrap();
    assert_ok(&out);

    assert!(fs::symlink_metadata(home.path("pkg/vibe-spec")).is_ok());
    assert!(!home.path("pkg/vibe-flow").exists(), "{}", out.text());
    let map = tooling_map(&out.text());
    assert_eq!(
        map.get("vibe-spec").map(String::as_str),
        Some("installed"),
        "{}",
        out.text()
    );
    let text = out.text();
    let flow = tooling_line(&text, "vibe-flow").unwrap();
    assert!(flow.starts_with("tooling vibe-flow not-needed"), "{flow}");
    assert!(flow.contains("--only"), "{flow}");
}

#[test]
fn only_superpowers_plans_no_feature_dev() {
    let (home, kit) = claude_home("tooling-only");
    let out = install(&home, &kit, &["--yes", "--only=superpowers"]);
    assert_ok(&out);
    let text = out.text();

    let map = tooling_map(&text);
    assert_eq!(
        map.get("superpowers").map(String::as_str),
        Some("installed"),
        "{text}"
    );
    // `--only` narrows Claude's marketplace set, so feature-dev is wanted by nobody.
    let feature =
        tooling_line(&text, "feature-dev").unwrap_or_else(|| panic!("no feature-dev row: {text}"));
    assert!(
        feature.starts_with("tooling feature-dev not-needed"),
        "{feature}"
    );
    assert!(
        feature.contains("--only") || feature.contains("claude"),
        "{feature}"
    );
    assert!(
        plugin_installs(&home)
            .iter()
            .all(|c| !c.iter().any(|a| a.contains("feature-dev"))),
        "{:?}",
        home.claude_calls()
    );
}

/// A home the dialogue can ask in: two detected harnesses and a git work tree at its root.
fn dialogue_home(name: &str) -> (Home, std::path::PathBuf) {
    let home = Home::with_store(name);
    for dir in [".claude", ".codex"] {
        fs::create_dir_all(home.path(dir)).unwrap();
    }
    fake_claude(&home);
    fake_host(&home, "codex");
    let kit = toolkit(&home);
    common::git::init_repo(&home.dir);
    (home, kit)
}

/// A 16-hex-digit run as `<hash>`. `state.json` carries hashes of the store and of each
/// projection; they include the home's own skill paths, so two homes can never share them.
fn scrub_hashes(text: &str) -> String {
    let flush = |run: &mut String, out: &mut String| {
        if run.len() == 16 && run.chars().all(|c| c.is_ascii_hexdigit()) {
            out.push_str("<hash>");
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    let (mut out, mut run) = (String::with_capacity(text.len()), String::new());
    for c in text.chars() {
        if c.is_ascii_hexdigit() {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

/// Every file and link under the home with the home's own path spelled `<home>`, so two homes
/// built the same way compare equal. Modification times and the command logs are dropped.
fn comparable(home: &Home) -> BTreeMap<String, Vec<u8>> {
    let root = home.dir.to_string_lossy().into_owned();
    let flatten = |bytes: &[u8]| -> Vec<u8> {
        String::from_utf8_lossy(bytes)
            .replace(&root, "<home>")
            .into_bytes()
    };
    let mut out = BTreeMap::new();
    for (rel, entry) in snapshot(home) {
        let bytes = match entry {
            Entry::File(b, _) => {
                let text = String::from_utf8_lossy(&b).replace(&root, "<home>");
                scrub_hashes(&text).into_bytes()
            }
            Entry::Link(target) => flatten(target.to_string_lossy().as_bytes()),
            Entry::Dir => Vec::new(),
        };
        out.insert(rel, bytes);
    }
    out
}

/// A toolkit outside both homes, so `store.json`'s `skills.sources` — and therefore the store
/// hash — is the same in a pair of homes being compared.
fn shared_kit(name: &str) -> (std::path::PathBuf, vibe_core::testscratch::Scratch) {
    let owner = vibe_core::testscratch::scratch("vibe-test", name);
    let dir = (*owner).to_path_buf();
    for (sub, skill) in [
        ("vibe", "flow"),
        ("vibe-root", "vibe"),
        ("spec", "spec"),
        ("review", "review"),
        ("task", "task"),
        ("config", "config"),
    ] {
        let path = dir.join(sub).join("SKILL.md");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            format!("---\nname: {skill}\ndescription: Toolkit {skill}.\n---\n"),
        )
        .unwrap();
    }
    (dir, owner)
}

#[test]
fn yes_and_the_dialogue_defaults_produce_the_same_install() {
    // Two homes built identically; one accepts the defaults with `--yes`, the other answers
    // `Enter` at both dialogue prompts. The resulting trees and reports must be identical.
    let (yes_home, _yes_kit) = dialogue_home("tooling-yes");
    let (asked_home, _asked_kit) = dialogue_home("tooling-asked");
    let (kit, _keep) = shared_kit("tooling-shared-kit");

    let yes = install(&yes_home, &kit, &["--yes"]);
    assert_ok(&yes);
    assert!(
        !yes.text().contains("wire which harnesses?"),
        "{}",
        yes.text()
    );

    let asked = asked_home.vibe_with_stdin(
        &["install", "--toolkit", kit.to_str().unwrap()],
        &[("VIBE_INTERACTIVE", "1")],
        "\n\ny\n",
    );
    assert_ok(&asked);
    let text = asked.text();
    assert!(text.contains("wire which harnesses?"), "{text}");
    assert!(text.contains("where should vibe write?"), "{text}");

    let (left, right) = (comparable(&yes_home), comparable(&asked_home));
    let differing: Vec<String> = left
        .keys()
        .chain(right.keys())
        .filter(|k| left.get(*k) != right.get(*k))
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if !differing.is_empty() {
        let show = |map: &BTreeMap<String, Vec<u8>>| -> String {
            map.get(".local/state/vibe/state.json")
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_default()
        };
        let (a, b) = (show(&left), show(&right));
        let first = a
            .lines()
            .zip(b.lines())
            .position(|(x, y)| x != y)
            .unwrap_or(0);
        let window = |s: &str| -> String {
            s.lines()
                .skip(first.saturating_sub(2))
                .take(6)
                .collect::<Vec<_>>()
                .join("\n")
        };
        panic!(
            "interactive defaults and --yes diverged at {}\n--yes:\n{}\n--asked:\n{}",
            differing.join(", "),
            window(&a),
            window(&b)
        );
    }
    assert_eq!(
        tooling_map(&yes.text()),
        tooling_map(&text),
        "the reports diverged"
    );
}

#[test]
fn the_dialogue_narrows_the_harnesses_and_can_choose_the_repository() {
    let (home, kit) = dialogue_home("tooling-dialogue-answers");
    // `1` is `claude` (detected order) and `2` is this repo.
    let out = home.vibe_with_stdin(
        &["install", "--toolkit", kit.to_str().unwrap()],
        &[("VIBE_INTERACTIVE", "1")],
        "1\n2\ny\n",
    );
    assert_ok(&out);
    assert!(home.read("AGENTS.md").contains("vibe:instructions:start"));
    // Claude only: the fake codex was never asked to install a plugin.
    assert!(
        !home.claude_calls().is_empty() && home.host_calls("codex").is_empty(),
        "{:?} / {:?}",
        home.claude_calls(),
        home.host_calls("codex")
    );
    let map = tooling_map(&out.text());
    // The dialogue chose repository scope, so the marketplace plugins are the user-scope
    // install's business and this run reports them as such.
    assert_eq!(
        map.get("superpowers").map(String::as_str),
        Some("not-needed"),
        "{}",
        out.text()
    );
    assert!(
        tooling_line(&out.text(), "superpowers").is_some_and(|l| l.contains("user scope")),
        "{}",
        out.text()
    );
}

#[test]
fn scope_repo_writes_the_repository_and_user_scope_does_not() {
    let (home, kit) = claude_home("tooling-scope-repo");
    let repo = home.path("repo");
    common::git::init_repo(&repo);
    let out = home.vibe_in(
        &repo,
        &[
            "install",
            "--toolkit",
            kit.to_str().unwrap(),
            "--yes",
            "--scope=repo",
        ],
        &[],
    );
    assert_ok(&out);
    assert!(
        fs::read_to_string(repo.join("AGENTS.md"))
            .unwrap()
            .contains("vibe:instructions:start"),
        "{}",
        out.text()
    );

    let (user_home, user_kit) = claude_home("tooling-scope-user");
    let user_repo = user_home.path("repo");
    common::git::init_repo(&user_repo);
    let out = user_home.vibe_in(
        &user_repo,
        &[
            "install",
            "--toolkit",
            user_kit.to_str().unwrap(),
            "--yes",
            "--scope=user",
        ],
        &[],
    );
    assert_ok(&out);
    assert!(!user_repo.join("AGENTS.md").exists(), "{}", out.text());

    // `global` is the same store as `user`; anything else is a usage error.
    let again = user_home.vibe_in(
        &user_repo,
        &[
            "install",
            "--toolkit",
            user_kit.to_str().unwrap(),
            "--yes",
            "--scope=global",
        ],
        &[],
    );
    assert_ok(&again);
    assert!(!user_repo.join("AGENTS.md").exists());
    let bad = user_home.vibe_in(&user_repo, &["install", "--yes", "--scope=elsewhere"], &[]);
    assert_eq!(bad.code, 2, "{}\n{}", bad.text(), bad.stderr);
    assert!(
        bad.stderr.contains("repo, user or global"),
        "{}",
        bad.stderr
    );
}

#[test]
fn scope_repo_outside_a_repository_is_a_usage_error() {
    let (home, kit) = claude_home("tooling-scope-norepo");
    let outside = home.path("plain");
    fs::create_dir_all(&outside).unwrap();
    let out = home.vibe_in(
        &outside,
        &[
            "install",
            "--toolkit",
            kit.to_str().unwrap(),
            "--yes",
            "--scope=repo",
        ],
        &[],
    );
    assert_eq!(out.code, 2, "{}\n{}", out.text(), out.stderr);
    assert!(out.stderr.contains("no git repository"), "{}", out.stderr);
}

#[test]
fn an_unknown_only_id_is_a_usage_error_that_names_the_known_ones() {
    let (home, kit) = claude_home("tooling-only-unknown");
    let out = install(&home, &kit, &["--only=nope"]);
    assert_eq!(out.code, 2, "{}\n{}", out.text(), out.stderr);
    assert!(out.stderr.contains("nope"), "{}", out.stderr);
    for id in ["vibe-spec", "superpowers", "jq"] {
        assert!(out.stderr.contains(id), "{}", out.stderr);
    }
    assert!(!home.path(".claude/CLAUDE.md").exists());
}

// tooling-skill-reliability/1: disabled rows remain visible when nothing is eligible.
#[test]
fn dialogue_shows_all_disabled_hosts_before_refusing() {
    let home = Home::new("tooling-all-disabled");
    fs::create_dir_all(home.path(".factory")).unwrap();
    let kit = toolkit(&home);
    let before = snapshot(&home);
    let out = home.vibe_with_stdin(
        &["install", "--toolkit", kit.to_str().unwrap()],
        &[("VIBE_INTERACTIVE", "1")],
        "",
    );
    assert!(
        out.text().contains("Droid") && out.text().contains("CLI not found"),
        "{}",
        out.text()
    );
    assert_ne!(out.code, 0);
    assert_eq!(snapshot(&home), before);
}

// tooling-skill-reliability/1: a failed preview never requests approval or writes.
#[test]
fn dialogue_preview_failure_stops_before_confirmation() {
    let (home, kit) = dialogue_home("tooling-preview-error");
    let missing = home.path("missing-directory");
    let before = snapshot(&home);
    let out = home.vibe_with_stdin(
        &[
            "install",
            "--codex",
            "--local",
            missing.to_str().unwrap(),
            "--toolkit",
            kit.to_str().unwrap(),
        ],
        &[("VIBE_INTERACTIVE", "1")],
        "y\n",
    );
    assert_ne!(out.code, 0);
    assert!(!out.text().contains("Install now?"), "{}", out.text());
    assert_eq!(snapshot(&home), before);
}

// tooling-skill-reliability/1: a closed terminal cannot authorize installation.
#[test]
fn dialogue_eof_keeps_the_home_and_host_calls_unchanged() {
    let (home, kit) = dialogue_home("tooling-dialogue-eof");
    let before = snapshot(&home);
    let out = home.vibe_with_stdin(
        &["install", "--toolkit", kit.to_str().unwrap()],
        &[("VIBE_INTERACTIVE", "1")],
        "\n\n",
    );
    assert!(out.text().contains("Install now?"), "{}", out.text());
    assert_eq!(snapshot(&home), before);
    assert!(home.claude_calls().is_empty());
    assert!(home.host_calls("codex").is_empty());
}

// tooling-skill-reliability/1: decline at confirmation leaves all destinations untouched.
#[test]
fn dialogue_decline_and_eof_at_each_prompt_do_not_write() {
    for (i, input) in ["", "\n", "\n\n", "\n\ny", "\n\nn\n", "\n\n\n"]
        .iter()
        .enumerate()
    {
        let (home, kit) = dialogue_home(&format!("tooling-decline-{i}"));
        let before = snapshot(&home);
        let _ = home.vibe_with_stdin(
            &["install", "--toolkit", kit.to_str().unwrap()],
            &[("VIBE_INTERACTIVE", "1")],
            input,
        );
        assert_eq!(snapshot(&home), before, "input {input:?}");
        assert!(home.claude_calls().is_empty());
        assert!(home.host_calls("codex").is_empty());
    }
}

// tooling-skill-reliability/1: an explicit host does not suppress scope selection.
#[test]
fn dialogue_honours_explicit_host_and_local_destination() {
    let (home, kit) = dialogue_home("tooling-explicit-scope");
    let out = home.vibe_with_stdin(
        &[
            "install",
            "--claude",
            "--local",
            home.dir.to_str().unwrap(),
            "--toolkit",
            kit.to_str().unwrap(),
        ],
        &[("VIBE_INTERACTIVE", "1")],
        "n\n",
    );
    let text = out.text();
    assert!(!text.contains("wire which harnesses?"), "{text}");
    assert!(!text.contains("where should vibe write?"), "{text}");
    assert!(text.contains(home.dir.to_str().unwrap()), "{text}");
    assert!(text.contains("Install now?"), "{text}");
}

// tooling-skill-reliability/1: OpenCode is eligible from configuration alone.
#[test]
fn dialogue_shows_config_only_host_and_rejects_disabled_selection() {
    let home = Home::new("tooling-config-only");
    fs::create_dir_all(home.path(".config/opencode")).unwrap();
    fs::create_dir_all(home.path(".claude")).unwrap();
    let kit = toolkit(&home);
    let before = snapshot(&home);
    let out = home.vibe_with_stdin(
        &["install", "--toolkit", kit.to_str().unwrap()],
        &[("VIBE_INTERACTIVE", "1")],
        "claude\nopencode\nn\n",
    );
    let text = out.text();
    assert!(
        text.contains("opencode") && text.contains("CLI not found") && text.contains("disabled"),
        "{text}"
    );
    assert_eq!(snapshot(&home), before);
}

// tooling-skill-reliability/2: a partial manifest selection must preserve unselected extras.
#[test]
fn only_preserves_owned_unselected_marketplace_plugins() {
    let (home, kit) = claude_home("tooling-only-preserve");
    assert_ok(&install(&home, &kit, &["--yes"]));
    let initial_calls = home.claude_calls().len();
    assert_ok(&install(&home, &kit, &["--yes", "--only=superpowers"]));
    assert_ok(&install(&home, &kit, &["--yes", "--only=jq"]));
    let calls = home.claude_calls();
    assert!(
        !calls[initial_calls..]
            .iter()
            .any(|args| args.iter().any(|arg| arg == "uninstall")),
        "{calls:?}"
    );
    let state = fs::read_to_string(home.path(".local/state/vibe/state.json")).unwrap();
    assert!(
        state.contains("feature-dev@claude-plugins-official"),
        "{state}"
    );
    assert!(
        state.contains("superpowers@claude-plugins-official"),
        "{state}"
    );
}

// tooling-skill-reliability/3: owned but absent plugins are repaired from live evidence.
#[test]
fn install_repairs_confirmed_missing_extra_then_does_not_repeat() {
    let (home, kit) = claude_home("tooling-live-repair");
    assert_ok(&install(&home, &kit, &["--yes"]));
    let bin = home.bin_dir().join("claude");
    let list = home.path("listing.txt");
    let log = home.path("repair.log");
    fs::write(&list, "feature-dev@claude-plugins-official\n").unwrap();
    common::write_exec(
        &bin,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nif [ \"$1 $2\" = 'plugin list' ]; then cat '{}'; fi\nif [ \"$1 $2\" = 'plugin install' ]; then printf '%s\\n' \"$3\" >> '{}'; fi\nexit 0\n",
            log.display(),
            list.display(),
            list.display()
        ),
    );
    assert_ok(&install(&home, &kit, &["--yes"]));
    let calls = fs::read_to_string(&log).unwrap();
    assert!(
        calls.contains("plugin install superpowers@claude-plugins-official"),
        "{calls}"
    );
    fs::write(
        &list,
        "feature-dev@claude-plugins-official\nsuperpowers@claude-plugins-official\n",
    )
    .unwrap();
    fs::write(&log, "").unwrap();
    assert_ok(&install(&home, &kit, &["--yes"]));
    let calls = fs::read_to_string(&log).unwrap();
    assert!(
        !calls.contains("plugin install superpowers@claude-plugins-official"),
        "{calls}"
    );
}

// tooling-skill-reliability/3: a listed user-owned plugin is present and not adopted.
#[test]
fn install_preserves_listed_unowned_plugins() {
    let (home, kit) = claude_home("tooling-preexisting");
    home.write(
        "claude-live-plugins",
        "feature-dev@claude-plugins-official\nsuperpowers@claude-plugins-official\n",
    );
    let out = install(&home, &kit, &["--yes"]);
    assert_ok(&out);
    assert!(!plugin_installs(&home).iter().any(|args| {
        args.iter()
            .any(|arg| arg.ends_with("@claude-plugins-official"))
    }));
    let state = fs::read_to_string(home.path(".local/state/vibe/state.json")).unwrap();
    assert!(!state.contains("feature-dev@claude-plugins-official"));
    assert!(!state.contains("superpowers@claude-plugins-official"));
}

// tooling-skill-reliability/1: store-disabled hosts are never preselected.
#[test]
fn dialogue_refuses_store_disabled_only_host_without_writes() {
    let home = Home::new("tooling-store-disabled");
    fs::create_dir_all(home.path(".config/opencode")).unwrap();
    fs::create_dir_all(home.path(".config/vibe")).unwrap();
    fs::write(
        home.path(".config/vibe/store.json"),
        r#"{"harnesses":{"opencode":{"enabled":false}}}"#,
    )
    .unwrap();
    let kit = toolkit(&home);
    let before = snapshot(&home);
    let out = home.vibe_with_stdin(
        &["install", "--toolkit", kit.to_str().unwrap()],
        &[("VIBE_INTERACTIVE", "1")],
        "\n\ny\n",
    );
    assert_ne!(out.code, 0, "{}", out.text());
    assert!(out.text().contains("disabled in store"), "{}", out.text());
    assert_eq!(snapshot(&home), before);
}

// tooling-skill-reliability/1: a missing explicitly selected CLI does not block eligible hosts.
#[test]
fn dialogue_previews_eligible_subset_of_explicit_hosts() {
    let home = Home::new("tooling-explicit-partial");
    fs::create_dir_all(home.path(".config/opencode")).unwrap();
    let kit = toolkit(&home);
    let out = home.vibe_with_stdin(
        &[
            "install",
            "--opencode",
            "--claude",
            "--global",
            "--toolkit",
            kit.to_str().unwrap(),
        ],
        &[("VIBE_INTERACTIVE", "1")],
        "y\n",
    );
    assert!(
        out.text().contains("Install now?"),
        "{} {}",
        out.text(),
        out.stderr
    );
    assert!(
        out.text().contains("host opencode") && out.text().contains("host claude failed"),
        "{} {}",
        out.text(),
        out.stderr
    );
}

// tooling-skill-reliability/3: partial success records the first plugin for retry.
#[test]
fn partial_extra_failure_retains_first_success_and_retry_only_installs_missing() {
    let (home, kit) = claude_home("tooling-extra-partial");
    let args = [
        "install",
        "--toolkit",
        kit.to_str().unwrap(),
        "--yes",
        "--claude",
    ];
    let first = home.vibe(
        &args,
        &[("FAKE_FAIL_MATCH", "superpowers@claude-plugins-official")],
    );
    assert_ne!(first.code, 0, "{}", first.text());
    let state = fs::read_to_string(home.path(".local/state/vibe/state.json")).unwrap();
    assert!(
        state.contains("feature-dev@claude-plugins-official"),
        "{state}"
    );
    assert!(
        !state.contains("superpowers@claude-plugins-official"),
        "{state}"
    );
    let before = home.claude_mutating_calls().len();
    assert_ok(&home.vibe(&args, &[]));
    let calls = home.claude_mutating_calls();
    assert!(
        !calls[before..].iter().any(|args| args
            .iter()
            .any(|arg| arg == "feature-dev@claude-plugins-official")),
        "{calls:?}"
    );
    assert!(
        calls[before..].iter().any(|args| args
            .iter()
            .any(|arg| arg == "superpowers@claude-plugins-official")),
        "{calls:?}"
    );
}

// tooling-skill-reliability/3: failed removal keeps both ownership records for retry.
#[test]
fn failed_extra_uninstall_retains_ownership_until_retry() {
    let (home, kit) = claude_home("tooling-extra-uninstall-failure");
    assert_ok(&install(&home, &kit, &["--yes"]));
    let args = [
        "install",
        "--toolkit",
        kit.to_str().unwrap(),
        "--yes",
        "--claude",
        "--no-plugins",
    ];
    let first = home.vibe(
        &args,
        &[("FAKE_FAIL_MATCH", "feature-dev@claude-plugins-official")],
    );
    assert_ne!(first.code, 0, "{}", first.text());
    let state = fs::read_to_string(home.path(".local/state/vibe/state.json")).unwrap();
    assert!(
        state.contains("feature-dev@claude-plugins-official"),
        "{state}"
    );
    assert!(
        state.contains("superpowers@claude-plugins-official"),
        "{state}"
    );
    assert_ok(&home.vibe(&args, &[]));
    let state = fs::read_to_string(home.path(".local/state/vibe/state.json")).unwrap();
    assert!(
        !state.contains("feature-dev@claude-plugins-official"),
        "{state}"
    );
    assert!(
        !state.contains("superpowers@claude-plugins-official"),
        "{state}"
    );
}

// tooling-skill-reliability/1: even a native listing can write to the home.
#[test]
fn preview_never_runs_host_cli_with_listing_side_effects() {
    let (home, kit) = claude_home("tooling-preview-host-side-effect");
    let marker = home.path("listing-side-effect");
    common::write_exec(
        &home.bin_dir().join("claude"),
        &format!(
            "#!/bin/sh\nprintf changed > '{}'\nexit 0\n",
            marker.display()
        ),
    );
    let before = snapshot(&home);
    let out = install(&home, &kit, &["--yes", "--dry-run", "--claude"]);
    assert_ok(&out);
    assert!(!marker.exists());
    assert_eq!(snapshot(&home), before);
}

// tooling-skill-reliability/3: official marketplace registration survives failed extras and disabling.
#[test]
fn droid_marketplace_receipt_survives_failure_and_disable_enable() {
    let home = Home::with_store("tooling-droid-marketplace-retry");
    fs::create_dir_all(home.path(".factory")).unwrap();
    fake_host(&home, "droid");
    let kit = toolkit(&home);
    let args = [
        "install",
        "--toolkit",
        kit.to_str().unwrap(),
        "--yes",
        "--droid",
    ];
    let failed = home.vibe(
        &args,
        &[("FAKE_FAIL_MATCH", "superpowers@claude-plugins-official")],
    );
    assert_ne!(failed.code, 0, "{}", failed.text());
    let before = home.host_calls("droid").len();
    assert_ok(&home.vibe(&args, &[]));
    let calls = home.host_calls("droid");
    assert!(
        !calls[before..].iter().any(|args| args
            .iter()
            .any(|v| v == "https://github.com/anthropics/claude-plugins-official.git")),
        "{calls:?}"
    );
    assert_ok(&install(&home, &kit, &["--yes", "--droid", "--no-plugins"]));
    let before = home.host_calls("droid").len();
    assert_ok(&home.vibe(&args, &[]));
    let calls = home.host_calls("droid");
    assert!(
        !calls[before..].iter().any(|args| args
            .iter()
            .any(|v| v == "https://github.com/anthropics/claude-plugins-official.git")),
        "{calls:?}"
    );
}

// tooling-skill-reliability/3: explicit plugin selection overrides the store in live verdicts.
#[test]
fn explicit_plugin_with_empty_store_set_still_requires_live_presence() {
    let (home, kit) = claude_home("tooling-explicit-live-verdict");
    home.write_json(
        ".config/vibe/store.json",
        r#"{"v":1,"harnesses":{},"plugins":{"install":[]}}"#,
    );
    common::write_exec(&home.bin_dir().join("claude"), "#!/bin/sh\nexit 0\n");
    let out = install(
        &home,
        &kit,
        &["--yes", "--claude", "--plugin", "superpowers"],
    );
    assert_ne!(out.code, 0, "{}", out.text());
    assert!(
        out.text().contains("tooling superpowers missing"),
        "{}",
        out.text()
    );
    assert!(out.text().contains("host claude failed"), "{}", out.text());
}

// tooling-skill-reliability/3: failed native listing leaves the owned extras pending.
#[test]
fn failed_plugin_listing_preserves_ownership_and_reports_failure() {
    let (home, kit) = claude_home("tooling-list-failed");
    assert_ok(&install(&home, &kit, &["--yes"]));
    let before = home.claude_mutating_calls().len();
    let args = [
        "install",
        "--toolkit",
        kit.to_str().unwrap(),
        "--yes",
        "--claude",
        "--no-plugins",
    ];
    let out = home.vibe(&args, &[("FAKE_FAIL_MATCH", "list")]);
    assert_ne!(out.code, 0, "{}", out.text());
    let state = fs::read_to_string(home.path(".local/state/vibe/state.json")).unwrap();
    assert!(state.contains("feature-dev@claude-plugins-official"));
    assert!(state.contains("superpowers@claude-plugins-official"));
    assert!(
        !home.claude_mutating_calls()[before..]
            .iter()
            .any(|args| args.iter().any(|a| a == "uninstall"))
    );
}

// tooling-skill-reliability/3: unrelated selections need no native marketplace listing.
#[test]
fn unrelated_only_and_empty_no_plugins_do_not_query_marketplace() {
    for (i, flag) in ["--only=jq", "--no-plugins"].iter().enumerate() {
        let (home, kit) = claude_home(&format!("tooling-no-extra-query-{i}"));
        let args = [
            "install",
            "--toolkit",
            kit.to_str().unwrap(),
            "--yes",
            "--claude",
            flag,
        ];
        let out = home.vibe(&args, &[("FAKE_FAIL_MATCH", "list")]);
        assert_ok(&out);
        assert!(
            !home
                .claude_calls()
                .iter()
                .any(|call| call.as_slice() == ["plugin", "list"])
        );
    }
}

// tooling-skill-reliability/1: explicit disabled host is a failed request.
#[test]
fn explicit_disabled_host_fails_with_reason() {
    let home = Home::new("tooling-explicit-disabled");
    fs::create_dir_all(home.path(".config/vibe")).unwrap();
    fs::write(
        home.path(".config/vibe/store.json"),
        r#"{"harnesses":{"opencode":{"enabled":false}}}"#,
    )
    .unwrap();
    let kit = toolkit(&home);
    let out = install(&home, &kit, &["--yes", "--opencode"]);
    assert_ne!(out.code, 0, "{}", out.text());
    assert!(
        out.stderr.contains("opencode: disabled in store"),
        "{}",
        out.stderr
    );
    assert!(
        out.text().contains("host opencode failed"),
        "{}",
        out.text()
    );
}

// tooling-skill-reliability/3: uninstall keeps the shared registry, then reinstall reuses it.
#[test]
fn droid_full_uninstall_reinstall_reuses_official_marketplace() {
    let home = Home::with_store("tooling-droid-full-reinstall");
    fs::create_dir_all(home.path(".factory")).unwrap();
    fake_host(&home, "droid");
    let kit = toolkit(&home);
    let args = [
        "install",
        "--toolkit",
        kit.to_str().unwrap(),
        "--yes",
        "--droid",
    ];
    assert_ok(&home.vibe(&args, &[]));
    assert_ok(&home.vibe(&["uninstall", "--droid", "--global"], &[]));
    let before = home.host_mutating_calls("droid").len();
    assert_ok(&home.vibe(&args, &[]));
    let calls = home.host_mutating_calls("droid");
    assert!(
        !calls[before..].iter().any(|args| args
            .iter()
            .any(|v| v == "https://github.com/anthropics/claude-plugins-official.git")),
        "{calls:?}"
    );
    assert!(
        calls[before..].iter().any(|args| args
            .iter()
            .any(|v| v == "superpowers@claude-plugins-official")),
        "{calls:?}"
    );
}

// tooling-skill-reliability/3: Droid refuses a user install when a project copy exists.
#[test]
fn droid_project_scope_conflict_reports_failure_without_removing_project_plugin() {
    let home = Home::with_store("tooling-droid-project-conflict");
    fs::create_dir_all(home.path(".factory")).unwrap();
    fake_host(&home, "droid");
    let kit = toolkit(&home);
    let args = [
        "install",
        "--toolkit",
        kit.to_str().unwrap(),
        "--yes",
        "--droid",
    ];
    assert_ok(&home.vibe(&args, &[]));
    fs::write(
        home.path("droid-live-plugins"),
        format!(
            "vibe@{} Enabled user abc\nsuperpowers@claude-plugins-official Enabled project abc\n",
            env!("CARGO_PKG_VERSION")
        ),
    )
    .unwrap();
    let before = home.host_mutating_calls("droid").len();
    let out = home.vibe(&args, &[("FAKE_FAIL_MATCH", "superpowers@claude-plugins-official"), ("FAKE_FAIL_TEXT", "Error: Plugin is already installed at project scope. Uninstall it first to change scope.")]);
    assert_ne!(out.code, 0, "{}", out.text());
    assert!(out.text().contains("host droid failed"), "{}", out.text());
    assert!(
        out.text().contains("tooling superpowers missing"),
        "{}",
        out.text()
    );
    assert!(
        out.stderr.contains("already installed at project scope"),
        "{}",
        out.stderr
    );
    let calls = home.host_mutating_calls("droid");
    assert!(
        !calls[before..]
            .iter()
            .any(|args| args.iter().any(|arg| arg == "uninstall")),
        "{calls:?}"
    );
}
