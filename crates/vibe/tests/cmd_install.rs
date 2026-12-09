#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! `vibe install` end to end.
mod cmd_support;
mod common;
use std::fs;
use std::path::Path;
use std::process::Command;

use cmd_support::*;
use common::{Home, Out};
use vibe_core::json::{self, Value};

const ALL: [&str; 2] = ["--harness", "claude,codex,opencode,droid"];

fn assert_ok(out: &Out) {
    assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
}

/// A store home with the official marketplace's plugins switched off. These fixtures test
/// vibe's own plugin, whose argv they pin exactly; `plugin_extras.rs` owns the extras and
/// `default_install_adds_the_marketplace_plugins` pins them end to end.
fn store_home(name: &str) -> Home {
    let home = Home::with_store(name);
    home.write_json(
        ".config/vibe/store.json",
        r#"{"v":1,"harnesses":{"codex":{"enabled":true}},"skills":{"sources":[]},"plugins":{"install":[]}}"#,
    );
    home
}

fn is_link(home: &Home, rel: &str) -> bool {
    fs::symlink_metadata(home.path(rel)).is_ok_and(|m| m.file_type().is_symlink())
}

/// The `session-start` hook command of the plugin tree `vibe install` materialized for `host`.
fn plugin_session_start(home: &Home, host: &str) -> String {
    let plugins = home.path(".local/share/vibe/plugins");
    let version = fs::read_dir(&plugins)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let doc = match host {
        "codex" => json::parse(
            &fs::read_to_string(version.join("codex/.codex-plugin/plugin.json")).unwrap(),
        )
        .unwrap()
        .path(&["hooks"])
        .unwrap()
        .clone(),
        _ => json::parse(
            &fs::read_to_string(version.join(format!("{host}/hooks/hooks.json"))).unwrap(),
        )
        .unwrap(),
    };
    doc.path(&["hooks", "SessionStart"])
        .unwrap()
        .as_array()
        .unwrap()[0]
        .path(&["hooks"])
        .unwrap()
        .as_array()
        .unwrap()[0]
        .path(&["command"])
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}

/// The plugin calls (`<host> plugin ...`) a fake host CLI logged, `plugin` dropped.
fn plugin_calls(home: &Home, host: &str) -> Vec<Vec<String>> {
    let calls = if host == "claude" {
        home.claude_mutating_calls()
    } else {
        home.host_mutating_calls(host)
    };
    calls
        .into_iter()
        .filter(|c| c.first().is_some_and(|a| a == "plugin"))
        .map(|c| c[1..].to_vec())
        .collect()
}

#[test]
fn install_fresh_home_wires_all_five() {
    let home = store_home("install-fresh");
    common::fake_all(&home);
    let kit = toolkit(&home);
    let out = install(&home, &kit, &ALL);
    assert_ok(&out);
    let text = out.text();
    assert!(text.lines().any(|l| l.starts_with("wrote ")), "{text}");
    assert!(text.lines().any(|l| l.starts_with("linked ")), "{text}");
    assert!(text.contains("claude mcp add local"), "{text}");
    assert!(
        text.lines()
            .any(|l| l == "note codex: trust the new hook with /hooks"),
        "{text}"
    );

    assert!(home.path(".config/vibe/store.json").is_file());
    assert!(home.path(".config/vibe/skills").is_dir());
    let claude_md = home.read(".claude/CLAUDE.md");
    assert!(claude_md.contains("vibe:store"), "{claude_md}");
    assert!(claude_md.contains("Use the shared tools."), "{claude_md}");
    // The plugin replaces the old SessionStart entries: no hook file is written.
    for rel in [
        ".claude/settings.json",
        ".codex/hooks.json",
        ".factory/hooks.json",
    ] {
        assert!(!home.path(rel).exists(), "{rel}");
    }
    for host in ["claude", "codex", "droid"] {
        assert!(
            plugin_session_start(&home, host)
                .ends_with(&format!("hook session-start --host {host}")),
            "{host}"
        );
    }
    assert!(
        home.read(".codex/AGENTS.md")
            .contains("Use the shared tools.")
    );
    assert!(home.read(".codex/config.toml").contains("vibe:store"));
    assert!(
        home.read(".factory/AGENTS.md")
            .contains("Use the shared tools.")
    );
    assert!(home.read(".factory/mcp.json").contains("\"local\""));
    let plugin = home.read(".config/opencode/plugins/vibe.ts");
    assert_eq!(plugin.lines().next(), Some("// vibe:opencode-shim v1"));
    for rel in [
        ".claude/skills/spec",
        ".claude/skills/a",
        ".agents/skills/vibe",
        ".agents/skills/flow",
        ".agents/skills/spec",
        ".agents/skills/review",
        ".agents/skills/task",
        ".agents/skills/config",
        ".agents/skills/a",
    ] {
        assert!(is_link(&home, rel), "{rel}");
    }
    let calls: Vec<_> = home
        .claude_mutating_calls()
        .into_iter()
        .filter(|c| c[0] == "mcp")
        .collect();
    assert_eq!(calls.len(), 2, "{calls:?}");
    for call in &calls {
        assert_eq!(call[..3], ["mcp", "add-json", "--scope"]);
    }
    assert_eq!(plugin_calls(&home, "claude").len(), 2);
    assert_eq!(plugin_calls(&home, "codex").len(), 2);
    assert_eq!(plugin_calls(&home, "droid").len(), 2);
    let st = state(&home);
    assert_eq!(st.path(&["store_hash"]).unwrap().as_str().unwrap(), "");
}

#[test]
fn install_wires_only_detected_harnesses_and_stamps() {
    let home = store_home("install-detect");
    common::fake_claude(&home);
    common::fake_host(&home, "codex");
    fs::create_dir_all(home.path(".codex")).unwrap();
    let kit = toolkit(&home);
    let out = install(&home, &kit, &[]);
    assert_ok(&out);
    let text = out.text();
    for id in ["opencode", "droid"] {
        assert!(
            text.lines()
                .any(|l| l == format!("note {id}: not detected \u{2014} pass --{id} to wire it")),
            "{text}"
        );
    }
    assert!(!text.contains("note claude: not detected"), "{text}");
    assert!(!text.contains("note codex: not detected"), "{text}");
    assert!(home.read(".claude/CLAUDE.md").contains("vibe:store"));
    assert!(home.read(".codex/AGENTS.md").contains("vibe:store"));
    assert!(!home.path(".factory").exists());
    assert!(!home.path(".config/opencode").exists());
    let st = state(&home);
    assert_ne!(st.path(&["store_hash"]).unwrap().as_str().unwrap(), "");
    common::fake_host(&home, "droid");
    let forced = install(&home, &kit, &["--droid"]);
    assert_ok(&forced);
    assert!(home.read(".factory/AGENTS.md").contains("vibe:store"));
    assert!(
        !forced
            .text()
            .lines()
            .any(|l| l.starts_with("note ") && l.contains("not detected")),
        "{}",
        forced.text()
    );
}

#[test]
fn install_creates_store_skeleton_and_projects_its_instructions() {
    let home = Home::new("install-skeleton");
    common::fake_all(&home);
    let kit = toolkit(&home);
    let out = install(&home, &kit, &ALL);
    assert_ok(&out);
    for rel in ["store.json", "AGENTS.md", "mcp.json"] {
        assert!(home.path(&format!(".config/vibe/{rel}")).is_file(), "{rel}");
    }
    assert!(home.path(".config/vibe/skills").is_dir());
    assert!(
        home.read(".codex/AGENTS.md")
            .contains("vibe store: edit this file")
    );
    assert!(home.read(".claude/CLAUDE.md").contains("vibe:store"));
    let again = install(&home, &kit, &ALL);
    assert_ok(&again);
    assert!(again.text().contains("nothing to do"), "{}", again.text());
}

#[test]
fn install_second_run_changes_nothing() {
    let home = store_home("install-twice");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &[]));
    mirror_claude_json(&home);
    clear_claude_log(&home);
    let before = snapshot(&home);
    let out = install(&home, &kit, &[]);
    assert_ok(&out);
    assert!(out.text().contains("nothing to do"), "{}", out.text());
    assert_eq!(snapshot(&home), before);
    assert!(home.claude_mutating_calls().is_empty());
}

#[test]
fn install_real_shape_preserves_everything() {
    let home = Home::real_shaped("install-real");
    common::fake_all(&home);
    let kit = toolkit(&home);
    let before = snapshot(&home);
    let out = install(&home, &kit, &[]);
    assert_ok(&out);
    let after = snapshot(&home);
    let untouched = [
        ".claude/AGENTS.md",
        ".config/opencode/AGENTS.md",
        ".config/opencode/opencode.json",
        ".config/agent-stack/mcp.json",
        ".claude.json",
        ".claude/skills/hub-skill",
        ".claude/skills/foreign-link",
        ".claude/skills/own-skill/SKILL.md",
        ".claude/skills/other-real/SKILL.md",
        ".agents/skills/hub-skill/SKILL.md",
    ];
    for rel in untouched {
        assert_eq!(before.get(rel), after.get(rel), "{rel}");
    }
    assert!(is_link(&home, ".claude/AGENTS.md"));
    assert_eq!(
        home.read(".claude/AGENTS.md"),
        home.read(".config/opencode/AGENTS.md")
    );
    // The plugin carries vibe's hooks: the user's own hook files are not rewritten at all.
    for rel in [
        ".claude/settings.json",
        ".codex/hooks.json",
        ".factory/hooks.json",
    ] {
        assert_eq!(before.get(rel), after.get(rel), "{rel}");
    }
    assert!(home.read(".claude/settings.json").contains("\"Stop\""));
    assert!(home.read(".factory/mcp.json").contains("\"mesh\""));
    let toml = home.read(".codex/config.toml");
    assert!(toml.starts_with("model = \"gpt-5\"\n"), "{toml}");
    assert!(toml.contains("[mcp_servers.github]"), "{toml}");
    assert!(
        home.read(".codex/AGENTS.md")
            .starts_with("# Global rules\n\nA drifted copy of the rules.\n")
    );
    assert!(home.claude_mutating_calls().iter().all(|c| c[0] != "mcp"));
    // The marketplace's three calls (no `plugins` key in this store: the default applies),
    // then vibe's own two.
    assert_eq!(plugin_calls(&home, "claude").len(), 5);
}

#[test]
fn install_dry_run_writes_nothing() {
    let home = store_home("install-dry");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    let before = snapshot(&home);
    let out = install(&home, &kit, &["--dry-run"]);
    assert_ok(&out);
    let text = out.text();
    assert!(
        text.lines().any(|l| l.starts_with("would write ")),
        "{text}"
    );
    assert!(text.lines().any(|l| l.starts_with("would link ")), "{text}");
    assert!(
        text.lines()
            .all(|l| !l.starts_with("wrote ") && !l.contains("would wrote")),
        "{text}"
    );
    assert_eq!(snapshot(&home), before);
    assert!(!home.path(".local/state/vibe").exists());
    assert!(!home.path(".claude").exists());
    assert!(home.claude_mutating_calls().is_empty());
}

#[test]
fn install_refused_target_does_not_block_others() {
    let home = store_home("install-refused");
    common::fake_all(&home);
    home.write(".factory/mcp.json", "{ nope");
    let kit = toolkit(&home);
    let out = install(&home, &kit, &ALL);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    let text = out.text();
    assert!(
        text.lines()
            .any(|l| l.starts_with("refused ") && l.contains("mcp.json")),
        "{text}"
    );
    assert_eq!(home.read(".factory/mcp.json"), "{ nope");
    assert!(
        home.read(".codex/AGENTS.md")
            .contains("Use the shared tools.")
    );
    assert_eq!(plugin_calls(&home, "claude").len(), 2);
    assert!(home.path(".config/opencode/plugins/vibe.ts").is_file());
}

#[test]
fn install_finds_toolkit_via_flag_and_env() {
    let home = store_home("install-toolkit");
    common::fake_all(&home);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--harness", "codex"]));
    let sources = |home: &Home| -> Vec<String> {
        let doc = json::parse(&home.read(".config/vibe/store.json")).unwrap();
        doc.path(&["skills", "sources"])
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(sources(&home), [kit.display().to_string()]);
    let again = home.vibe(
        &["install", ALL[0], ALL[1]],
        &[("VIBE_TOOLKIT", kit.to_str().unwrap())],
    );
    assert_ok(&again);
    assert_eq!(sources(&home), [kit.display().to_string()]);

    let other = store_home("install-toolkit-env");
    common::fake_all(&other);
    other.write_json(
        ".config/vibe/store.json",
        r#"{"v":1,"skills":{"sources":["/elsewhere"]}}"#,
    );
    let kit = toolkit(&other);
    let out = other.vibe(
        &["install", ALL[0], ALL[1]],
        &[("VIBE_TOOLKIT", kit.to_str().unwrap())],
    );
    assert_ok(&out);
    assert_eq!(
        sources(&other),
        ["/elsewhere".to_string(), kit.display().to_string()]
    );
    assert!(is_link(&other, ".agents/skills/spec"));
}

#[test]
fn install_toolkit_not_found_is_a_note_and_never_walks_ancestors() {
    let home = store_home("install-no-toolkit");
    common::fake_claude(&home);
    let bad = non_toolkit(&home);
    let out = home.vibe(&["install"], &[("VIBE_TOOLKIT", bad.to_str().unwrap())]);
    assert_ok(&out);
    assert!(
        out.text()
            .lines()
            .any(|l| l == format!("note toolkit not found at {}", bad.display())),
        "{}",
        out.text()
    );
    let doc = json::parse(&home.read(".config/vibe/store.json")).unwrap();
    assert_eq!(
        doc.path(&["skills", "sources"])
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert!(!is_link(&home, ".agents/skills/spec"));
    let flag = home.vibe(&["install", "--toolkit", bad.to_str().unwrap()], &[]);
    assert_ok(&flag);
    assert!(
        flag.text().contains("note toolkit not found at"),
        "{}",
        flag.text()
    );
}

#[test]
fn install_no_literal_secrets_written() {
    let home = store_home("install-secrets");
    common::fake_all(&home);
    let kit = toolkit(&home);
    let args = [
        "install",
        "--toolkit",
        kit.to_str().unwrap(),
        ALL[0],
        ALL[1],
    ];
    let out = home.vibe(
        &args,
        &[
            ("VIBE_LOCAL_API_TOKEN", "SECRET-SENTINEL-123"),
            ("VIBE_REMOTE_AUTHORIZATION", "SECRET-SENTINEL-123"),
        ],
    );
    assert_ok(&out);
    assert!(!out.text().contains("SECRET-SENTINEL-123"));
    fn grep(dir: &std::path::Path, hits: &mut Vec<String>) {
        for e in fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                grep(&path, hits);
            } else if meta.is_file()
                && String::from_utf8_lossy(&fs::read(&path).unwrap())
                    .contains("SECRET-SENTINEL-123")
            {
                hits.push(path.display().to_string());
            }
        }
    }
    let mut hits = Vec::new();
    grep(&home.dir, &mut hits);
    assert!(hits.is_empty(), "{hits:?}");
    assert!(
        home.read(".factory/mcp.json")
            .contains("${VIBE_LOCAL_API_TOKEN}")
    );
}

#[cfg(unix)]
#[test]
fn hook_binary_moved_install_replaces_entry() {
    let home = store_home("install-moved");
    common::fake_all(&home);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &[]));
    mirror_claude_json(&home);
    assert_eq!(plugin_calls(&home, "claude").len(), 2);

    let moved_dir = home.path("moved");
    fs::create_dir_all(&moved_dir).unwrap();
    let moved = moved_dir.join("vibe");
    common::copy_exec(Path::new(env!("CARGO_BIN_EXE_vibe")), &moved);
    let mut cmd = Command::new(&moved);
    cmd.args([
        "install",
        "--toolkit",
        kit.to_str().unwrap(),
        ALL[0],
        ALL[1],
    ])
    .current_dir(&home.dir)
    .env_clear()
    .env(
        "PATH",
        format!("{}:/usr/bin:/bin", home.path("bin").display()),
    )
    .env("HOME", &home.dir)
    .env("LC_ALL", "C");
    let o = common::output(&mut cmd).unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let moved_canon = fs::canonicalize(&moved).unwrap();
    for id in ["claude", "codex", "droid"] {
        assert_eq!(
            plugin_session_start(&home, id),
            format!(
                "\"{}\" hook session-start --host {id}",
                moved_canon.display()
            )
        );
    }
    // A moved binary is an upgrade: the old plugin and marketplace go, the new ones come.
    let claude: Vec<String> = plugin_calls(&home, "claude")
        .iter()
        .skip(2)
        .map(|c| c[..2].join(" "))
        .collect();
    assert_eq!(
        claude,
        [
            "uninstall vibe@vibe",
            "marketplace remove",
            "marketplace add",
            "install vibe@vibe"
        ]
    );
    let plugin = home.read(".config/opencode/plugins/vibe.ts");
    assert!(
        plugin.contains(&moved_canon.display().to_string()),
        "{plugin}"
    );
    let st = state(&home);
    let bin = st
        .path(&["owned", "plugin_actions", "claude", "vibe_bin"])
        .unwrap();
    assert!(
        matches!(bin, Value::String(s) if s.contains("/moved/vibe")),
        "{bin:?}"
    );
}

#[test]
fn named_host_without_cli_errors_others_proceed() {
    let home = store_home("install-named-nocli");
    common::fake_host(&home, "codex");
    common::fake_host(&home, "droid");
    let kit = toolkit(&home);
    let out = install(&home, &kit, &ALL);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert!(
        out.stderr
            .contains("vibe: claude: `claude` CLI not found on PATH"),
        "{}",
        out.stderr
    );
    // Claude is skipped whole; the others are wired.
    assert!(!home.path(".claude").exists());
    assert!(home.claude_mutating_calls().is_empty());
    assert!(home.read(".codex/config.toml").contains("vibe:store"));
    assert!(home.read(".factory/mcp.json").contains("\"local\""));
    assert_eq!(plugin_calls(&home, "codex").len(), 2);
    assert_eq!(plugin_calls(&home, "droid").len(), 2);
    assert!(home.path(".config/opencode/plugins/vibe.ts").is_file());
}

#[test]
fn auto_detected_without_cli_is_a_note() {
    let home = store_home("install-auto-nocli");
    common::fake_host(&home, "droid");
    for dir in [".claude", ".codex"] {
        fs::create_dir_all(home.path(dir)).unwrap();
    }
    let kit = toolkit(&home);
    let out = install(&home, &kit, &[]);
    assert_ok(&out);
    let text = out.text();
    for id in ["claude", "codex"] {
        assert!(
            text.lines()
                .any(|l| l == format!("skip {id}: `{id}` CLI not found on PATH")),
            "{text}"
        );
        assert!(!home.path(&format!(".{id}/settings.json")).exists());
    }
    assert!(!home.path(".claude/CLAUDE.md").exists());
    assert_eq!(plugin_calls(&home, "droid").len(), 2);
}

#[test]
fn install_without_claude_cli_leaves_claude_mcp_out_of_date() {
    let home = store_home("install-noclaude-stale");
    for dir in [".claude", ".codex", ".factory", ".config/opencode"] {
        fs::create_dir_all(home.path(dir)).unwrap();
    }
    common::fake_host(&home, "codex");
    common::fake_host(&home, "droid");
    let kit = toolkit(&home);
    let out = install(&home, &kit, &[]);
    assert_ok(&out);
    assert!(
        out.text()
            .lines()
            .any(|l| l == "skip claude: `claude` CLI not found on PATH"),
        "{}",
        out.text()
    );
    let stale = "claude mcp: out of date \u{2014} run vibe config sync";
    let status = home.vibe(&["config", "status"], &[]);
    assert!(
        status.text().lines().any(|l| l == stale),
        "{}",
        status.text()
    );

    common::fake_claude(&home);
    assert_ok(&home.vibe(&["config", "sync"], &[]));
    assert!(
        home.claude_mutating_calls()
            .iter()
            .any(|c| c.get(1).is_some_and(|a| a == "add-json")),
        "{:?}",
        home.claude_mutating_calls()
    );
    let status = home.vibe(&["config", "status"], &[]);
    assert!(!status.text().contains("claude mcp:"), "{}", status.text());
}

#[test]
fn install_proceeds_with_symlinked_store_files() {
    let home = Home::new("install-symlinked-store");
    common::fake_all(&home);
    home.write(
        "dotfiles/store.json",
        "{\"v\":1,\"skills\":{\"sources\":[]}}\n",
    );
    home.write("dotfiles/AGENTS.md", "# Linked rules\n");
    home.write("dotfiles/mcp.json", "{\"mcpServers\":{}}\n");
    fs::create_dir_all(home.path(".config/vibe")).unwrap();
    for f in ["store.json", "AGENTS.md", "mcp.json"] {
        std::os::unix::fs::symlink(
            home.path(&format!("dotfiles/{f}")),
            home.path(&format!(".config/vibe/{f}")),
        )
        .unwrap();
    }
    let kit = toolkit(&home);
    let out = install(&home, &kit, &["--harness", "claude,codex"]);
    assert_ok(&out);
    assert!(home.read(".codex/AGENTS.md").contains("# Linked rules"));
    assert!(
        out.text().contains("note toolkit not added: "),
        "{}",
        out.text()
    );
    assert_eq!(
        home.read("dotfiles/store.json"),
        "{\"v\":1,\"skills\":{\"sources\":[]}}\n"
    );
    for f in ["store.json", "AGENTS.md", "mcp.json"] {
        assert!(is_link(&home, &format!(".config/vibe/{f}")), "{f}");
    }
}

#[test]
fn install_notes_a_hook_binary_inside_a_build_directory() {
    let home = store_home("install-build-note");
    common::fake_all(&home);
    let kit = toolkit(&home);
    // global-store Task 10: the fixture owns the build path, independent of Cargo's target dir.
    let bin = home.path("build/target/debug/vibe");
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_vibe"), &bin).unwrap();
    let output = Command::new(&bin)
        .args([
            "install",
            "--toolkit",
            kit.to_str().unwrap(),
            "--harness",
            "codex",
        ])
        .current_dir(&home.dir)
        .env_clear()
        .env("HOME", &home.dir)
        .env(
            "PATH",
            format!(
                "{}:{}:/usr/bin:/bin",
                home.path("bin").display(),
                bin.parent().unwrap().display()
            ),
        )
        .output()
        .unwrap();
    let out = Out {
        code: output.status.code().unwrap(),
        stdout: output.stdout,
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    };
    assert_ok(&out);
    assert!(
        plugin_session_start(&home, "codex")
            .starts_with(&format!("\"{}\" hook session-start", bin.display()))
    );
    assert!(
        out.text().lines().any(|l| l.starts_with("note hook binary ")
            && l.ends_with(
                " is inside a build directory \u{2014} re-run vibe install after installing vibe on PATH"
            )),
        "{}",
        out.text()
    );
}

#[test]
fn hook_binary_prefers_the_path_spelling_of_the_running_binary() {
    use std::os::unix::fs::symlink;
    let home = store_home("install-path-spelling");
    common::fake_all(&home);
    let kit = toolkit(&home);
    let real_dir = home.path("pkg/real");
    fs::create_dir_all(&real_dir).unwrap();
    let real = real_dir.join("vibe");
    common::copy_exec(Path::new(env!("CARGO_BIN_EXE_vibe")), &real);
    let shim_dir = home.path("pkg/shim");
    fs::create_dir_all(&shim_dir).unwrap();
    symlink(&real, shim_dir.join("vibe")).unwrap();
    let run = |bin: &std::path::Path, path: String| {
        let mut cmd = Command::new(bin);
        cmd.args([
            "install",
            "--toolkit",
            kit.to_str().unwrap(),
            "--harness",
            "codex",
        ])
        .current_dir(&home.dir)
        .env_clear()
        .env("PATH", path)
        .env("HOME", &home.dir)
        .env("LC_ALL", "C");
        let o = common::output(&mut cmd).unwrap();
        assert_eq!(
            o.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
        plugin_session_start(&home, "codex")
    };
    let on_path = run(
        &real,
        format!(
            "{}:{}:/usr/bin:/bin",
            home.path("bin").display(),
            shim_dir.display()
        ),
    );
    assert_eq!(
        on_path,
        format!(
            "\"{}\" hook session-start --host codex",
            shim_dir.join("vibe").display()
        )
    );
    let off_path = run(
        &real,
        format!("{}:/usr/bin:/bin", home.path("bin").display()),
    );
    assert_eq!(
        off_path,
        format!(
            "\"{}\" hook session-start --host codex",
            fs::canonicalize(&real).unwrap().display()
        )
    );
}

// global-store Task 9: a child link cannot escape the configured harness root.
#[test]
fn install_refuses_plugin_parent_escape_and_dangling_parent() {
    use std::os::unix::fs::symlink;
    for dangling in [false, true] {
        let home = store_home(if dangling {
            "install-plugin-dangling"
        } else {
            "install-plugin-escape"
        });
        let kit = toolkit(&home);
        fs::create_dir_all(home.path(".config/opencode")).unwrap();
        if !dangling {
            fs::create_dir_all(home.path("outside")).unwrap();
        }
        symlink(home.path("outside"), home.path(".config/opencode/plugins")).unwrap();
        let out = install(&home, &kit, &["--harness", "opencode"]);
        assert_eq!(out.code, 1, "{} {}", out.text(), out.stderr);
        assert!(!home.path("outside/vibe.ts").exists());
    }
}

// global-store Task 9: the configured root may intentionally point at a dotfiles directory.
#[test]
fn install_preserves_linked_harness_root_and_internal_parent_links() {
    use std::os::unix::fs::symlink;
    let home = store_home("install-linked-root");
    let kit = toolkit(&home);
    fs::create_dir_all(home.path("dotfiles/opencode/real-plugins")).unwrap();
    symlink(
        home.path("dotfiles/opencode"),
        home.path(".config/opencode"),
    )
    .unwrap();
    symlink(
        home.path("dotfiles/opencode/real-plugins"),
        home.path("dotfiles/opencode/plugins"),
    )
    .unwrap();
    assert_ok(&install(&home, &kit, &["--harness", "opencode"]));
    assert!(
        home.path("dotfiles/opencode/real-plugins/vibe.ts")
            .is_file()
    );
    assert_ok(&home.vibe(&["uninstall"], &[]));
    assert!(!home.path("dotfiles/opencode/real-plugins/vibe.ts").exists());
    assert!(is_link(&home, ".config/opencode"));
}

mod hosts {
    use std::path::Path;

    use vibe::cmd::install::{HostSel, Scope, check_cli, resolve_hosts, resolve_scope};
    use vibe::paths::{Harness, Paths};
    use vibe::plan::Note;
    use vibe_core::dirs::Env;

    use super::*;

    fn paths(home: &Home) -> Paths {
        let env = Env::new(
            [("HOME".to_string(), home.dir.to_string_lossy().into_owned())],
            false,
        );
        Paths::from_env(&env).unwrap()
    }

    fn cli(present: &'static [&'static str]) -> impl Fn(&str) -> bool {
        move |name| present.contains(&name)
    }

    #[test]
    fn resolve_hosts_autodetects_when_no_flag() {
        let home = Home::new("hosts-auto");
        fs::create_dir_all(home.path(".hermes")).unwrap();
        let sel = resolve_hosts(&paths(&home), &[], false, &cli(&["claude"]));
        assert_eq!(
            sel,
            HostSel {
                hosts: vec![Harness::Claude, Harness::Hermes],
                explicit: false
            }
        );
        let none = resolve_hosts(&paths(&Home::new("hosts-none")), &[], false, &cli(&[]));
        assert!(none.hosts.is_empty());
        assert!(!none.explicit);
    }

    #[test]
    fn resolve_hosts_honours_hermes_home_and_omp_dir() {
        let home = Home::new("hosts-dirs");
        let env = Env::new(
            [
                ("HOME".to_string(), home.dir.to_string_lossy().into_owned()),
                (
                    "HERMES_HOME".to_string(),
                    home.path("custom-hermes").to_string_lossy().into_owned(),
                ),
            ],
            false,
        );
        let p = Paths::from_env(&env).unwrap();
        fs::create_dir_all(home.path("custom-hermes")).unwrap();
        fs::create_dir_all(home.path(".omp/agent")).unwrap();
        assert_eq!(p.hermes_dir, home.path("custom-hermes"));
        assert_eq!(p.omp_dir, home.path(".omp/agent"));
        let sel = resolve_hosts(&p, &[], false, &cli(&[]));
        assert_eq!(sel.hosts, vec![Harness::Hermes, Harness::Omp]);
    }

    #[test]
    fn resolve_hosts_flags_are_explicit_and_deduplicated_in_canonical_order() {
        let home = Home::new("hosts-flags");
        let sel = resolve_hosts(
            &paths(&home),
            &[Harness::Omp, Harness::Claude, Harness::Omp],
            false,
            &cli(&[]),
        );
        assert_eq!(sel.hosts, vec![Harness::Claude, Harness::Omp]);
        assert!(sel.explicit);
    }

    #[test]
    fn resolve_hosts_all_selects_every_host_without_forcing() {
        let home = Home::new("hosts-all");
        let sel = resolve_hosts(&paths(&home), &[], true, &cli(&[]));
        assert_eq!(sel.hosts, Harness::ALL.to_vec());
        assert!(!sel.explicit);
    }

    #[test]
    fn resolve_hosts_named_host_without_cli_is_explicit_error() {
        let home = Home::new("hosts-explicit");
        let p = paths(&home);
        let sel = resolve_hosts(
            &p,
            &[Harness::Omp, Harness::Claude],
            false,
            &cli(&["claude"]),
        );
        assert!(sel.explicit);
        let check = check_cli(&sel, &cli(&["claude"]));
        assert_eq!(check.ready, vec![Harness::Claude]);
        assert_eq!(check.errors.len(), 1, "{:?}", check.errors);
        assert!(check.errors[0].contains("omp"), "{:?}", check.errors);
        assert!(check.notes.is_empty());
    }

    #[test]
    fn auto_detected_host_without_cli_is_skipped_with_a_note() {
        let home = Home::new("hosts-skip");
        fs::create_dir_all(home.path(".hermes")).unwrap();
        let p = paths(&home);
        let sel = resolve_hosts(&p, &[], false, &cli(&[]));
        assert_eq!(sel.hosts, vec![Harness::Hermes]);
        let check = check_cli(&sel, &cli(&[]));
        assert!(check.ready.is_empty());
        assert!(check.errors.is_empty());
        match check.notes.as_slice() {
            [Note::Skipped(text)] => assert!(text.contains("hermes"), "{text}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn scope_local_defaults_to_the_git_root_of_cwd() {
        let home = Home::new("scope-root");
        fs::create_dir_all(home.path("repo/.git")).unwrap();
        fs::create_dir_all(home.path("repo/a/b")).unwrap();
        let cwd = home.path("repo/a/b");
        assert_eq!(
            resolve_scope(Some(None), &cwd).unwrap(),
            Scope::Local(home.path("repo"))
        );
        assert_eq!(resolve_scope(None, &cwd).unwrap(), Scope::Global);
    }

    #[test]
    fn scope_local_dir_is_taken_as_given_and_made_absolute() {
        let home = Home::new("scope-dir");
        let cwd = home.path("here");
        fs::create_dir_all(&cwd).unwrap();
        let abs = home.path("elsewhere");
        assert_eq!(
            resolve_scope(Some(Some(abs.as_path())), &cwd).unwrap(),
            Scope::Local(abs)
        );
        assert_eq!(
            resolve_scope(Some(Some(Path::new("rel"))), &cwd).unwrap(),
            Scope::Local(cwd.join("rel"))
        );
    }

    #[test]
    fn scope_local_without_a_git_root_is_an_error() {
        let home = Home::new("scope-nogit");
        // The temp dir may itself sit inside a repository; only assert when it does not.
        let cwd = home.path("plain");
        fs::create_dir_all(&cwd).unwrap();
        let inside_repo = cwd.ancestors().any(|a| a.join(".git").exists());
        if !inside_repo {
            assert!(resolve_scope(Some(None), &cwd).is_err());
        }
    }
}

#[test]
fn harness_flag_alias_still_parses() {
    let home = store_home("install-alias");
    common::fake_all(&home);
    for dir in [".claude", ".codex", ".factory", ".config/opencode"] {
        fs::create_dir_all(home.path(dir)).unwrap();
    }
    let kit = toolkit(&home);
    let alias = install(&home, &kit, &["--harness", "claude,codex", "--dry-run"]);
    assert_ok(&alias);
    let flags = install(&home, &kit, &["--claude", "--codex", "--dry-run"]);
    assert_ok(&flags);
    assert_eq!(alias.text(), flags.text());
    assert!(alias.text().contains(".codex"), "{}", alias.text());
    assert!(!alias.text().contains(".factory"), "{}", alias.text());
    assert!(!alias.text().contains("opencode"), "{}", alias.text());
}

#[test]
fn install_all_flag_wires_every_host_dir() {
    let home = store_home("install-all-flag");
    common::fake_all(&home);
    let kit = toolkit(&home);
    let out = install(&home, &kit, &["--all", "--dry-run"]);
    assert_ok(&out);
    for needle in [".claude", ".codex", ".factory", "opencode"] {
        assert!(out.text().contains(needle), "{needle}: {}", out.text());
    }
    // Hermes is provisioned now: its hooks, hub and servers go into the profile's config.
    assert!(
        !out.text().contains("hermes: not yet provisioned"),
        "{}",
        out.text()
    );
    assert!(out.text().contains(".hermes/config.yaml"), "{}", out.text());
    // OMP is provisioned now: its plugin goes in through the `omp` CLI.
    assert!(
        !out.text().contains("omp: not yet provisioned"),
        "{}",
        out.text()
    );
    assert!(
        out.text().contains("omp plugin marketplace add"),
        "{}",
        out.text()
    );
}

#[test]
fn install_local_dir_must_exist() {
    let home = store_home("install-local-missing");
    let kit = toolkit(&home);
    let out = install(&home, &kit, &["--local", "no-such-dir", "--dry-run"]);
    assert_eq!(out.code, 2, "{}\n{}", out.text(), out.stderr);
    assert!(out.stderr.contains("not a directory"), "{}", out.stderr);
}

#[test]
fn uninstall_and_doctor_accept_host_and_scope_flags() {
    let home = Home::new("host-flags-accepted");
    // Nothing is installed: both commands run and say so, instead of refusing the flags.
    for args in [
        &["uninstall", "--omp"][..],
        &["doctor", "--omp"][..],
        &["doctor", "--json"][..],
    ] {
        let out = home.vibe(args, &[]);
        assert_ne!(out.code, 2, "{args:?}: {}", out.stderr);
    }
    assert_eq!(home.vibe(&["uninstall", "--omp"], &[]).code, 0);
}

// --- plugin install through the host CLIs (Task 6) ---------------------------------------

/// The object at `keys` inside `v`.
fn obj_at<'a>(v: &'a mut Value, keys: &[&str]) -> &'a mut json::Object {
    let mut cur = v;
    for k in keys {
        cur = cur.as_object_mut().unwrap().get_mut(k).unwrap();
    }
    cur.as_object_mut().unwrap()
}

fn s(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| p.to_string()).collect()
}

/// `<data>/plugins/<version>` as `vibe install` lays it down in `home`.
fn marketplace_dir(home: &Home) -> String {
    home.path(&format!(
        ".local/share/vibe/plugins/{}",
        env!("CARGO_PKG_VERSION")
    ))
    .display()
    .to_string()
}

/// A repository directory (a `.git` entry is all `--local` needs) under the home.
fn repo(home: &Home) -> std::path::PathBuf {
    let dir = home.path("repo");
    fs::create_dir_all(dir.join(".git")).unwrap();
    dir
}

#[test]
fn claude_global_runs_marketplace_add_then_install_user_scope() {
    let home = store_home("plugin-claude-global");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--claude"]));
    assert_eq!(
        plugin_calls(&home, "claude"),
        [
            s(&[
                "marketplace",
                "add",
                &marketplace_dir(&home),
                "--scope",
                "user"
            ]),
            s(&["install", "vibe@vibe", "-s", "user", "-y"]),
        ]
    );
    let st = state(&home);
    let action = st
        .path(&["owned", "plugin_actions", "claude"])
        .expect("recorded");
    assert_eq!(
        action.path(&["marketplace_dir"]).and_then(Value::as_str),
        Some(marketplace_dir(&home).as_str())
    );
    assert_eq!(
        action.path(&["scope"]).and_then(Value::as_str),
        Some("user")
    );
    // The materialized tree is what the host was pointed at.
    assert!(home.path(".local/share/vibe/plugins").is_dir());
    assert!(
        fs::metadata(format!(
            "{}/.claude-plugin/marketplace.json",
            marketplace_dir(&home)
        ))
        .is_ok()
    );
}

#[test]
fn claude_local_uses_project_scope() {
    let home = store_home("plugin-claude-local");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    let repo = repo(&home);
    assert_ok(&install(
        &home,
        &kit,
        &["--claude", "--local", repo.to_str().unwrap()],
    ));
    assert_eq!(
        plugin_calls(&home, "claude"),
        [
            s(&[
                "marketplace",
                "add",
                &marketplace_dir(&home),
                "--scope",
                "user"
            ]),
            s(&["install", "vibe@vibe", "-s", "project", "-y"]),
        ]
    );
    // Project scope is resolved from the repository: both calls run there.
    let plugin_cwds: Vec<_> = home
        .claude_mutating_calls()
        .iter()
        .zip(home.host_cwds("claude"))
        .filter(|(c, _)| c[0] == "plugin")
        .map(|(_, d)| d)
        .collect();
    assert_eq!(plugin_cwds, [repo.clone(), repo.clone()]);
    let st = state(&home);
    let key = format!("claude@{}", repo.display());
    assert!(
        st.path(&["owned", "plugin_actions", key.as_str()])
            .is_some()
    );
}

#[test]
fn codex_local_enables_in_project_config() {
    let home = store_home("plugin-codex-local");
    common::fake_host(&home, "codex");
    let kit = toolkit(&home);
    let repo = repo(&home);
    fs::create_dir_all(repo.join(".codex")).unwrap();
    fs::write(
        repo.join(".codex/config.toml"),
        "model = \"gpt-5\"\n\n[projects.\"/x\"]\ntrust_level = \"trusted\"\n",
    )
    .unwrap();
    let out = install(&home, &kit, &["--codex", "--local", repo.to_str().unwrap()]);
    assert_ok(&out);
    // Codex has no scope flag: the install is the user's, the project config enables it.
    assert_eq!(
        plugin_calls(&home, "codex"),
        [
            s(&["marketplace", "add", &marketplace_dir(&home)]),
            s(&["add", "vibe@vibe"]),
        ]
    );
    let toml = fs::read_to_string(repo.join(".codex/config.toml")).unwrap();
    assert!(toml.starts_with("model = \"gpt-5\"\n"), "{toml}");
    assert!(
        toml.contains("[plugins.\"vibe@vibe\"]\nenabled = true\n"),
        "{toml}"
    );
    // Re-running changes nothing.
    let before = toml.clone();
    let again = install(&home, &kit, &["--codex", "--local", repo.to_str().unwrap()]);
    assert_ok(&again);
    assert_eq!(
        fs::read_to_string(repo.join(".codex/config.toml")).unwrap(),
        before
    );
    assert_eq!(plugin_calls(&home, "codex").len(), 2);
}

#[test]
fn droid_install_scope_flag() {
    let home = store_home("plugin-droid-scope");
    common::fake_host(&home, "droid");
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--droid"]));
    // Droid names a local marketplace after its directory: the version.
    let id = format!("vibe@{}", env!("CARGO_PKG_VERSION"));
    assert_eq!(
        plugin_calls(&home, "droid"),
        [
            s(&["marketplace", "add", &marketplace_dir(&home)]),
            s(&["install", &id, "--scope", "user"]),
        ]
    );
    let repo = repo(&home);
    assert_ok(&install(
        &home,
        &kit,
        &["--droid", "--local", repo.to_str().unwrap()],
    ));
    // The marketplace is registered once; the project scope only installs.
    assert_eq!(
        plugin_calls(&home, "droid")[2..],
        [s(&["install", &id, "--scope", "project"])]
    );
    assert_eq!(home.host_cwds("droid").last(), Some(&repo));
}

#[test]
fn omp_scope_flag() {
    let home = store_home("plugin-omp-scope");
    common::fake_host(&home, "omp");
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--omp"]));
    // OMP names a marketplace after the `name` in its catalog (`vibe`), not its directory.
    assert_eq!(
        plugin_calls(&home, "omp"),
        [
            s(&["marketplace", "add", &marketplace_dir(&home)]),
            s(&["install", "vibe@vibe", "--scope", "user"]),
        ]
    );
    let repo = repo(&home);
    assert_ok(&install(
        &home,
        &kit,
        &["--omp", "--local", repo.to_str().unwrap()],
    ));
    // The marketplace is registered once; the project scope only installs, from the repository.
    assert_eq!(
        plugin_calls(&home, "omp")[2..],
        [s(&["install", "vibe@vibe", "--scope", "project"])]
    );
    assert_eq!(home.host_cwds("omp").last(), Some(&repo));
    // The materialized marketplace is one OMP reads: its own catalog and an extension package.
    let dir = std::path::PathBuf::from(marketplace_dir(&home));
    let catalog: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(dir.join(".omp-plugin/marketplace.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(catalog["name"], "vibe");
    assert_eq!(catalog["plugins"][0]["source"], "./omp");
    let package: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.join("omp/package.json")).unwrap()).unwrap();
    assert_eq!(package["omp"]["extensions"][0], "./vibe.ts");
    let shim = fs::read_to_string(dir.join("omp/vibe.ts")).unwrap();
    assert!(shim.contains("const HOST = \"omp\";"), "{shim}");
    assert!(dir.join("omp/skills/spec/SKILL.md").is_file());
}

#[test]
fn omp_uninstall_runs_its_own_plugin_cli() {
    let home = store_home("plugin-omp-uninstall");
    common::fake_host(&home, "omp");
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--omp"]));
    let _ = fs::remove_file(home.path("omp-argv.log"));
    let out = home.vibe(&["uninstall"], &[]);
    assert_eq!(out.code, 0, "{} {}", out.text(), out.stderr);
    assert_eq!(
        plugin_calls(&home, "omp"),
        [
            s(&["uninstall", "vibe@vibe", "--scope", "user"]),
            s(&["marketplace", "remove", "vibe"]),
        ]
    );
}

#[test]
fn omp_store_projection_writes_instructions_and_mcp() {
    let home = store_home("plugin-omp-store");
    common::fake_host(&home, "omp");
    fs::create_dir_all(home.path(".omp/agent")).unwrap();
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--omp"]));
    assert!(home.path(".omp/agent/AGENTS.md").is_file());
    // No "not yet provisioned" note for OMP any more.
    let out = home.vibe(&["sync"], &[]);
    assert!(
        !out.text().contains("omp: not yet provisioned"),
        "{}",
        out.text()
    );
}

#[test]
fn opencode_install_local_and_global_and_migration() {
    let home = store_home("plugin-opencode-scopes");
    let kit = toolkit(&home);
    // A legacy store plugin from an earlier vibe.
    home.write(
        ".config/opencode/plugins/vibe-store.js",
        "// vibe:store-plugin v1\nold\n",
    );
    let proj = repo(&home);
    let local = install(
        &home,
        &kit,
        &["--opencode", "--local", proj.to_str().unwrap()],
    );
    assert_ok(&local);
    let text = fs::read_to_string(proj.join(".opencode/plugins/vibe.ts")).unwrap();
    assert_eq!(text.lines().next(), Some("// vibe:opencode-shim v1"));
    // An installed global plugin is kept current by every install, so the legacy store plugin
    // (which no vibe writes any more) is migrated here too; a local install creates no global
    // plugin from scratch.
    assert!(!home.path(".config/opencode/plugins/vibe-store.js").exists());
    assert_eq!(
        home.read(".config/opencode/plugins/vibe.ts").lines().next(),
        Some("// vibe:opencode-shim v1")
    );
    let fresh = store_home("plugin-opencode-local-only");
    let fresh_kit = toolkit(&fresh);
    let fresh_repo = repo(&fresh);
    assert_ok(&install(
        &fresh,
        &fresh_kit,
        &["--opencode", "--local", fresh_repo.to_str().unwrap()],
    ));
    assert!(fresh_repo.join(".opencode/plugins/vibe.ts").is_file());
    assert!(!fresh.path(".config/opencode/plugins/vibe.ts").exists());
    // A repeat global install changes nothing.
    assert_ok(&install(&home, &kit, &["--opencode"]));
    // Uninstall removes both files.
    let out = home.vibe(&["uninstall"], &[]);
    assert_eq!(out.code, 0, "{} {}", out.text(), out.stderr);
    assert!(!home.path(".config/opencode/plugins/vibe.ts").exists());
    assert!(!proj.join(".opencode/plugins/vibe.ts").exists());
}

#[test]
fn reinstall_runs_no_new_cli_calls_when_current() {
    let home = store_home("plugin-reinstall");
    common::fake_all(&home);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--claude", "--codex", "--droid"]));
    // Not vacuous: the first install did make the plugin calls.
    assert_eq!(plugin_calls(&home, "claude").len(), 2);
    assert_eq!(plugin_calls(&home, "codex").len(), 2);
    assert_eq!(plugin_calls(&home, "droid").len(), 2);
    mirror_claude_json(&home);
    clear_claude_log(&home);
    let _ = fs::remove_file(home.path("codex-argv.log"));
    let _ = fs::remove_file(home.path("droid-argv.log"));
    let out = install(&home, &kit, &["--claude", "--codex", "--droid"]);
    assert_ok(&out);
    assert!(
        home.claude_mutating_calls().is_empty(),
        "{:?}",
        home.claude_mutating_calls()
    );
    assert!(home.host_mutating_calls("codex").is_empty());
    assert!(home.host_mutating_calls("droid").is_empty());
    assert!(out.text().contains("nothing to do"), "{}", out.text());
}

#[test]
fn existing_settings_json_preserved_bytes() {
    let home = store_home("plugin-settings-bytes");
    common::fake_claude(&home);
    // Deliberately not canonical JSON: any rewrite would change the bytes.
    let settings = "{\"model\":   \"opus\",\n\n  \"hooks\": {\"Stop\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"/opt/x/stop\"}]}]}}";
    home.write(".claude/settings.json", settings);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--claude"]));
    assert_eq!(plugin_calls(&home, "claude").len(), 2, "plugin calls ran");
    assert_eq!(home.read(".claude/settings.json"), settings);
    // A project install leaves the global file alone too.
    let repo = repo(&home);
    assert_ok(&install(
        &home,
        &kit,
        &["--claude", "--local", repo.to_str().unwrap()],
    ));
    assert!(
        plugin_calls(&home, "claude").len() > 2,
        "project install ran too"
    );
    assert_eq!(home.read(".claude/settings.json"), settings);
}

#[test]
fn old_session_start_entry_is_replaced_by_the_plugin_and_user_entries_stay() {
    let home = store_home("plugin-legacy-hook");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    // A previous vibe wrote its own entry next to the user's and recorded it.
    let bin = env!("CARGO_BIN_EXE_vibe");
    let own = format!("\"{bin}\" hook session-start --harness claude");
    home.write_json(
        ".claude/settings.json",
        &format!(
            "{{\"hooks\":{{\"SessionStart\":[\
             {{\"matcher\":\"startup\",\"hooks\":[{{\"type\":\"command\",\"command\":\"/opt/thirdparty/hook\"}}]}},\
             {{\"matcher\":\"startup|resume|clear\",\"hooks\":[{{\"type\":\"command\",\"command\":{cmd},\"timeout\":10}}]}}]}}}}",
            cmd = json::to_compact(&Value::str(&own))
        ),
    );
    home.write_json(
        ".local/state/vibe/state.json",
        &format!(
            "{{\"v\":1,\"store_hash\":\"\",\"mcp_hash\":\"\",\"targets\":{{}},\"owned\":{{\"hooks\":{{\"claude\":{}}}}}}}",
            json::to_compact(&Value::str(&own))
        ),
    );
    assert_ok(&install(&home, &kit, &["--claude"]));
    let text = home.read(".claude/settings.json");
    assert!(text.contains("/opt/thirdparty/hook"), "{text}");
    assert!(
        !text.contains("hook session-start --harness claude"),
        "{text}"
    );
    assert!(state(&home).path(&["owned", "hooks", "claude"]).is_none());
}

#[test]
fn failing_host_does_not_block_others() {
    let home = store_home("plugin-failing-host");
    common::fake_all(&home);
    let kit = toolkit(&home);
    let out = home.vibe(
        &[
            "install",
            "--toolkit",
            kit.to_str().unwrap(),
            "--claude",
            "--codex",
            "--droid",
        ],
        &[("FAKE_FAIL_HOSTS", "codex")],
    );
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert!(
        out.stderr.contains("vibe: codex plugin marketplace add"),
        "{}",
        out.stderr
    );
    assert!(out.stderr.contains("codex exploded"), "{}", out.stderr);
    // The failed host's chain stops after its first failure; the others complete.
    assert_eq!(plugin_calls(&home, "codex").len(), 1);
    assert_eq!(plugin_calls(&home, "claude").len(), 2);
    assert_eq!(plugin_calls(&home, "droid").len(), 2);
    let st = state(&home);
    assert!(st.path(&["owned", "plugin_actions", "claude"]).is_some());
    assert!(st.path(&["owned", "plugin_actions", "droid"]).is_some());
    assert!(st.path(&["owned", "plugin_actions", "codex"]).is_none());
    // The next run retries only the failed host.
    let _ = fs::remove_file(home.path("droid-argv.log"));
    let retry = install(&home, &kit, &["--claude", "--codex", "--droid"]);
    assert_ok(&retry);
    assert_eq!(plugin_calls(&home, "codex").len(), 3);
    assert!(home.host_mutating_calls("droid").is_empty());
}

#[test]
fn upgrade_removes_old_marketplace_then_adds_new() {
    let home = store_home("plugin-upgrade");
    common::fake_all(&home);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--claude", "--droid"]));
    // Pretend the recorded install came from the previous release.
    let mut st = state(&home);
    for host in ["claude", "droid"] {
        let old = format!("{}/../0.3.9", marketplace_dir(&home));
        let name = if host == "droid" { "0.3.9" } else { "vibe" };
        let mut action = json::Object::new();
        for (k, v) in [
            ("marketplace_dir", old.as_str()),
            ("marketplace", name),
            ("plugin", &format!("vibe@{name}")),
            ("version", "0.3.9"),
            ("vibe_bin", "/old/vibe"),
            ("scope", "user"),
        ] {
            action.insert(k, Value::str(v));
        }
        obj_at(&mut st, &["owned", "plugin_actions"]).insert(host, Value::Object(action));
    }
    home.write(".local/state/vibe/state.json", &json::to_pretty(&st));
    clear_claude_log(&home);
    let _ = fs::remove_file(home.path("droid-argv.log"));
    assert_ok(&install(&home, &kit, &["--claude", "--droid"]));
    assert_eq!(
        plugin_calls(&home, "claude"),
        [
            s(&["uninstall", "vibe@vibe", "-s", "user"]),
            s(&["marketplace", "remove", "vibe"]),
            s(&[
                "marketplace",
                "add",
                &marketplace_dir(&home),
                "--scope",
                "user"
            ]),
            s(&["install", "vibe@vibe", "-s", "user", "-y"]),
        ]
    );
    // Droid left a marketplace per version: the old one goes by its own name.
    let id = format!("vibe@{}", env!("CARGO_PKG_VERSION"));
    assert_eq!(
        plugin_calls(&home, "droid"),
        [
            s(&["uninstall", "vibe@0.3.9", "--scope", "user"]),
            s(&["marketplace", "remove", "0.3.9"]),
            s(&["marketplace", "add", &marketplace_dir(&home)]),
            s(&["install", &id, "--scope", "user"]),
        ]
    );
    let action = state(&home);
    let version = action
        .path(&["owned", "plugin_actions", "droid", "version"])
        .and_then(Value::as_str);
    assert_eq!(version, Some(env!("CARGO_PKG_VERSION")));
}

#[test]
fn a_failing_removal_does_not_block_the_upgrade() {
    let home = store_home("plugin-upgrade-gone");
    common::fake_host(&home, "claude");
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--claude"]));
    let mut st = state(&home);
    obj_at(&mut st, &["owned", "plugin_actions", "claude"]).insert("version", Value::str("0.3.9"));
    home.write(".local/state/vibe/state.json", &json::to_pretty(&st));
    let _ = fs::remove_file(home.path("claude-argv.log"));
    // The old plugin is already gone: its uninstall exits 1. The upgrade carries on.
    let out = home.vibe(
        &["install", "--toolkit", kit.to_str().unwrap(), "--claude"],
        &[("FAKE_FAIL_MATCH", "uninstall")],
    );
    assert_ok(&out);
    let text = out.text();
    assert!(
        text.lines().any(
            |l| l.starts_with("note claude plugin uninstall vibe@vibe -s user: ")
                && l.ends_with(" \u{2014} continuing")
        ),
        "{text}"
    );
    let verbs: Vec<String> = plugin_calls(&home, "claude")
        .iter()
        .map(|c| c[0].clone())
        .collect();
    assert_eq!(
        verbs,
        ["uninstall", "marketplace", "marketplace", "install"]
    );
    let version = state(&home)
        .path(&["owned", "plugin_actions", "claude", "version"])
        .and_then(Value::as_str)
        .map(str::to_string);
    assert_eq!(version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
}

#[test]
fn all_flag_skips_hosts_without_cli_with_a_note() {
    let home = store_home("plugin-all-nocli");
    common::fake_host(&home, "droid");
    let kit = toolkit(&home);
    let out = install(&home, &kit, &["--all"]);
    assert_ok(&out);
    let text = out.text();
    for id in ["claude", "codex"] {
        assert!(
            text.lines()
                .any(|l| l == format!("skip {id}: `{id}` CLI not found on PATH")),
            "{text}"
        );
    }
    assert_eq!(plugin_calls(&home, "droid").len(), 2);
}

#[test]
fn codex_local_says_it_has_no_project_scope() {
    let home = store_home("plugin-codex-note");
    common::fake_host(&home, "codex");
    let kit = toolkit(&home);
    let repo = repo(&home);
    let out = install(&home, &kit, &["--codex", "--local", repo.to_str().unwrap()]);
    assert_ok(&out);
    let note =
        "note codex: no project scope; plugin installed for the user, project config enables it";
    assert!(out.text().lines().any(|l| l == note), "{}", out.text());
    // Global install says nothing of the kind.
    let global = store_home("plugin-codex-note-global");
    common::fake_host(&global, "codex");
    let kit = toolkit(&global);
    let out = install(&global, &kit, &["--codex"]);
    assert!(!out.text().contains("no project scope"), "{}", out.text());
}

#[test]
fn add_succeeds_install_fails_leaves_a_record_and_retry_completes() {
    let home = store_home("plugin-partial");
    common::fake_host(&home, "droid");
    let kit = toolkit(&home);
    let args = ["install", "--toolkit", kit.to_str().unwrap(), "--droid"];
    let out = home.vibe(&args, &[("FAKE_FAIL_MATCH", "install")]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert_eq!(plugin_calls(&home, "droid").len(), 2);
    // The marketplace is registered, so the state says so.
    let st = state(&home);
    let action = st
        .path(&["owned", "plugin_actions", "droid"])
        .expect("partial record");
    assert!(matches!(
        action.path(&["installed"]),
        Some(Value::Bool(false))
    ));
    // Droid refuses a second add of the same marketplace: the retry only installs.
    let retry = home.vibe(&args, &[]);
    assert_ok(&retry);
    let calls = plugin_calls(&home, "droid");
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert_eq!(calls[2][0], "install");
    let st = state(&home);
    assert!(matches!(
        st.path(&["owned", "plugin_actions", "droid", "installed"]),
        Some(Value::Bool(true))
    ));
    // A failed install followed by an uninstall still removes the marketplace.
    let other = store_home("plugin-partial-uninstall");
    common::fake_host(&other, "droid");
    let kit = toolkit(&other);
    let out = other.vibe(
        &["install", "--toolkit", kit.to_str().unwrap(), "--droid"],
        &[("FAKE_FAIL_MATCH", "install")],
    );
    assert_eq!(out.code, 1);
    assert_ok(&other.vibe(&["uninstall"], &[]));
    let removes: Vec<_> = plugin_calls(&other, "droid")
        .into_iter()
        .filter(|c| c[..2] == ["marketplace", "remove"])
        .collect();
    assert_eq!(removes.len(), 1, "{removes:?}");
}

#[test]
fn hermes_install_writes_every_section_once_and_uninstall_restores_the_file() {
    let home = store_home("hermes-cli");
    common::fake_host(&home, "hermes");
    let kit = toolkit(&home);
    let original = "model: x\nskills:\n  creation_nudge_interval: 15\n";
    home.write(".hermes/config.yaml", original);
    let out = install(&home, &kit, &["--hermes"]);
    assert_ok(&out);
    let text = home.read(".hermes/config.yaml");
    // The install and the store projection plan in one run: both sections, none lost.
    for owner in ["hermes-hooks", "hermes-skills", "hermes-mcp"] {
        assert_eq!(
            text.matches(&format!("# vibe:{owner}:begin")).count(),
            1,
            "{owner}\n{text}"
        );
    }
    assert!(text.contains("hook pre-tool --host hermes"), "{text}");
    assert!(text.contains("\"off\":"), "{text}");
    assert!(
        out.text().lines().any(|l| l.contains("--accept-hooks")),
        "{}",
        out.text()
    );
    // Consent stays the user's.
    assert!(!home.path(".hermes/shell-hooks-allowlist.json").exists());
    // A second run changes nothing.
    let again = install(&home, &kit, &["--hermes"]);
    assert_ok(&again);
    assert_eq!(home.read(".hermes/config.yaml"), text);
    assert!(
        !again.text().lines().any(|l| l.starts_with("wrote ")),
        "{}",
        again.text()
    );
    // Uninstall gives the user's file back byte for byte.
    assert_ok(&home.vibe(&["uninstall"], &[]));
    assert_eq!(home.read(".hermes/config.yaml"), original);
}

#[test]
fn hermes_local_install_falls_back_to_the_global_config_with_a_note() {
    let home = store_home("hermes-cli-local");
    common::fake_host(&home, "hermes");
    let kit = toolkit(&home);
    let repo = repo(&home);
    let out = install(
        &home,
        &kit,
        &["--hermes", "--local", repo.to_str().unwrap()],
    );
    assert_ok(&out);
    assert!(
        out.text()
            .lines()
            .any(|l| l.contains("hermes: no project scope")),
        "{}",
        out.text()
    );
    assert!(home.read(".hermes/config.yaml").contains("--host hermes"));
    assert!(!repo.join(".hermes").exists());
}

#[test]
fn hermes_needs_its_cli_like_the_other_hosts() {
    let home = store_home("hermes-cli-missing");
    let kit = toolkit(&home);
    // Named without the CLI: an error for that host, nothing written.
    let named = install(&home, &kit, &["--hermes"]);
    assert_eq!(named.code, 1, "{}\n{}", named.text(), named.stderr);
    assert!(
        named.text().contains("`hermes` CLI not found")
            || named.stderr.contains("`hermes` CLI not found"),
        "{}\n{}",
        named.text(),
        named.stderr
    );
    assert!(!home.path(".hermes/config.yaml").exists());
    // Detected by its directory only: skipped with a note.
    fs::create_dir_all(home.path(".hermes")).unwrap();
    let auto = install(&home, &kit, &[]);
    assert_ok(&auto);
    assert!(
        auto.text()
            .lines()
            .any(|l| l.starts_with("note skipped hermes")
                || l.contains("hermes: `hermes` CLI not found")),
        "{}",
        auto.text()
    );
    assert!(!home.path(".hermes/config.yaml").exists());
}

// --- the official marketplace's plugins --------------------------------------------------

/// The three calls the default Claude install makes for the marketplace, before vibe's own.
fn official_calls() -> Vec<Vec<String>> {
    vec![
        vec![
            "marketplace",
            "add",
            "anthropics/claude-plugins-official",
            "--scope",
            "user",
        ],
        vec![
            "install",
            "feature-dev@claude-plugins-official",
            "-s",
            "user",
            "-y",
        ],
        vec![
            "install",
            "superpowers@claude-plugins-official",
            "-s",
            "user",
            "-y",
        ],
    ]
    .into_iter()
    .map(|c: Vec<&str>| c.into_iter().map(str::to_string).collect())
    .collect()
}

#[test]
fn default_install_adds_the_marketplace_plugins() {
    let home = Home::with_store("install-extras-default");
    common::fake_all(&home);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &ALL));
    let claude = plugin_calls(&home, "claude");
    // Vibe's own marketplace and plugin come first, then the official set on top of it. Assert
    // membership rather than offsets: the plan's order is a product decision, not this test's.
    assert_eq!(claude.len(), 5, "{claude:?}");
    assert_eq!(
        claude[1],
        ["install", "vibe@vibe", "-s", "user", "-y"],
        "{claude:?}"
    );
    for want in official_calls() {
        assert!(claude.contains(&want), "{want:?} missing from {claude:?}");
    }
    // Codex takes superpowers only.
    let codex = plugin_calls(&home, "codex");
    assert!(
        codex.iter().any(|c| c
            == &["add", "superpowers@claude-plugins-official"]
                .map(str::to_string)
                .to_vec()),
        "{codex:?}"
    );
    assert!(
        !codex
            .iter()
            .any(|c| c.iter().any(|a| a.contains("feature-dev")))
    );
}

#[test]
fn no_plugins_flag_leaves_the_marketplace_alone() {
    let home = Home::with_store("install-extras-off");
    common::fake_all(&home);
    let kit = toolkit(&home);
    let mut args = ALL.to_vec();
    args.push("--no-plugins");
    assert_ok(&install(&home, &kit, &args));
    for host in ["claude", "codex", "droid", "omp"] {
        let calls = plugin_calls(&home, host);
        assert!(
            !calls
                .iter()
                .any(|c| c.iter().any(|a| a.contains("claude-plugins-official"))),
            "{host}: {calls:?}"
        );
    }
}

#[test]
fn plugin_flag_picks_the_set() {
    let home = Home::with_store("install-extras-pick");
    common::fake_all(&home);
    let kit = toolkit(&home);
    let mut args = ALL.to_vec();
    args.extend_from_slice(&["--plugin", "feature-dev"]);
    assert_ok(&install(&home, &kit, &args));
    let claude = plugin_calls(&home, "claude");
    assert!(
        claude.iter().any(|c| c
            == &[
                "install",
                "feature-dev@claude-plugins-official",
                "-s",
                "user",
                "-y"
            ]
            .map(str::to_string)
            .to_vec()),
        "{claude:?}"
    );
    assert!(
        !claude
            .iter()
            .any(|c| c.iter().any(|a| a.contains("superpowers"))),
        "{claude:?}"
    );
}

// cloud-install/4: the `--cloud` flag and its exclusive group.
#[test]
fn cloud_flag_combinations() {
    let home = Home::with_store("cloud-flags");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    let ok = install(&home, &kit, &["--claude-cloud"]);
    assert_ok(&ok);
    // Five: vibe's own marketplace and plugin, the official marketplace, and the two plugins the
    // flow delegates to (feature-dev, superpowers). A cloud session needs them most: a fresh
    // container starts with none, so every `superpowers:*` delegation would silently do nothing.
    let cloud_calls = plugin_calls(&home, "claude");
    assert_eq!(cloud_calls.len(), 6, "{}", ok.text());
    for needle in ["claude-plugins-official", "feature-dev@", "superpowers@"] {
        assert!(
            cloud_calls
                .iter()
                .any(|c| c.iter().any(|a| a.contains(needle))),
            "{needle} missing from the cloud install: {cloud_calls:?}"
        );
    }
    let both = install(&home, &kit, &["--claude-cloud", "--claude"]);
    assert_ok(&both);
    for args in [
        &["--claude-cloud", "--codex"][..],
        &["--claude-cloud", "--all"][..],
        &["--claude-cloud", "--claude", "--droid"][..],
    ] {
        let out = install(&home, &kit, args);
        assert_eq!(out.code, 2, "{args:?}: {}\n{}", out.text(), out.stderr);
        assert!(
            out.stderr.contains("--claude-cloud wires Claude Code on the web only; other cloud clients are not supported yet"),
            "{args:?}: {}",
            out.stderr
        );
    }
    for args in [
        &["--claude-cloud", "--global"][..],
        &["--claude-cloud", "--local"][..],
    ] {
        let out = install(&home, &kit, args);
        assert_eq!(out.code, 2, "{args:?}: {}\n{}", out.text(), out.stderr);
    }
}

// cloud-install/26: D-8, the flag names its one cloud client.
#[test]
fn old_cloud_flag_exits_2_with_the_rename_hint() {
    let home = Home::with_store("cloud-old-flag");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    let before = snapshot(&home);
    let out = install(&home, &kit, &["--cloud"]);
    assert_eq!(out.code, 2, "{}\n{}", out.text(), out.stderr);
    assert!(
        out.stderr.contains(
            "--cloud was renamed to --claude-cloud; only Claude Code on the web is supported"
        ),
        "{}",
        out.stderr
    );
    assert_eq!(snapshot(&home), before);
    assert!(home.claude_mutating_calls().is_empty());
}

#[test]
fn claude_cloud_prints_the_one_client_note() {
    let home = Home::with_store("cloud-note");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    let note = "claude-cloud: wired Claude Code only; other cloud clients are not supported yet";
    for extra in [&[][..], &["--dry-run"][..]] {
        let mut args = vec!["--claude-cloud"];
        args.extend_from_slice(extra);
        let out = install(&home, &kit, &args);
        assert_ok(&out);
        assert!(out.text().contains(note), "{args:?}: {}", out.text());
    }
}

#[test]
fn claude_cloud_outside_a_web_session_notes_the_local_load() {
    let home = Home::with_store("cloud-note-local");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    let kit = kit.to_str().unwrap();
    let args = ["install", "--toolkit", kit, "--claude-cloud", "--dry-run"];
    let local = home.vibe(&args, &[]);
    assert_ok(&local);
    assert!(
        local.text().contains(
            "claude-cloud: not in a Claude Code on the web session; the checkout-parent CLAUDE.md will also load in local sessions under "
        ),
        "{}",
        local.text()
    );
    let web = home.vibe(&args, &[("CLAUDE_CODE_REMOTE", "true")]);
    assert_ok(&web);
    assert!(
        !web.text()
            .contains("not in a Claude Code on the web session"),
        "{}",
        web.text()
    );
}

#[test]
fn claude_cloud_host_conflict_names_the_limit() {
    let home = Home::with_store("cloud-conflict");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    let out = install(&home, &kit, &["--claude-cloud", "--codex"]);
    assert_eq!(out.code, 2, "{}\n{}", out.text(), out.stderr);
    assert!(
        out.stderr.contains(
            "--claude-cloud wires Claude Code on the web only; other cloud clients are not supported yet"
        ),
        "{}",
        out.stderr
    );
}

#[test]
fn cloud_flag_dry_run_writes_nothing() {
    let home = Home::with_store("cloud-flags-dry");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    let before = snapshot(&home);
    let out = install(&home, &kit, &["--claude-cloud", "--dry-run"]);
    assert_ok(&out);
    assert_eq!(snapshot(&home), before);
    assert!(home.claude_mutating_calls().is_empty());
}

#[test]
fn cloud_flag_without_claude_exits_one() {
    let home = Home::with_store("cloud-flags-noclaude");
    let kit = toolkit(&home);
    let out = install(&home, &kit, &["--claude-cloud"]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert!(out.text().contains("claude"), "{}", out.text());
}

// cloud-install/5: a cloud install acts at user scope and never writes the repository.
fn cloud_repo(home: &Home, block: bool) -> std::path::PathBuf {
    let dir = home.path("work/repo");
    common::git::init_repo(&dir);
    if block {
        fs::write(
            dir.join("AGENTS.md"),
            "# repo\n<!-- vibe:instructions:start -->\nx\n<!-- vibe:instructions:end -->\n",
        )
        .unwrap();
        common::git::commit_all(&dir, "agents");
    }
    dir
}

fn cloud_install(home: &Home, cwd: &Path, extra: &[&str]) -> Out {
    cloud_install_env(home, cwd, extra, &[])
}

fn cloud_install_env(home: &Home, cwd: &Path, extra: &[&str], env: &[(&str, &str)]) -> Out {
    let kit = home.path("kit");
    if !kit.is_dir() {
        toolkit(home);
    }
    let mut args = vec![
        "install",
        "--toolkit",
        kit.to_str().unwrap(),
        "--claude-cloud",
    ];
    args.extend_from_slice(extra);
    home.vibe_in(cwd, &args, env)
}

/// What the real `claude plugin configure` leaves in the user's `settings.json`.
fn write_instruction_files(home: &Home, value: &str) {
    home.write_json(
        ".claude/settings.json",
        &format!(
            r#"{{"pluginConfigs":{{"cc-plugin-agents-md@builtin":{{"options":{{"instructionFiles":"{value}"}}}}}}}}"#
        ),
    );
}

#[test]
fn cloud_install_writes_nothing_in_the_repo() {
    let home = Home::with_store("cloud-no-repo-writes");
    common::fake_claude(&home);
    let repo = cloud_repo(&home, true);
    let out = cloud_install(&home, &repo, &[]);
    assert_ok(&out);
    assert_eq!(common::git::git(&repo, &["status", "--porcelain"]), "");
    assert!(!repo.join(".vibe").exists());
    assert!(!repo.join(".claude").exists());
    assert_eq!(
        plugin_calls(&home, "claude")[..2],
        [
            s(&[
                "marketplace",
                "add",
                &marketplace_dir(&home),
                "--scope",
                "user"
            ]),
            s(&["install", "vibe@vibe", "-s", "user", "-y"]),
        ]
    );
    // Five more, all user scope, never a project write: vibe's configure step, the official
    // marketplace and the two plugins the flow delegates to (feature-dev, superpowers).
    let calls = plugin_calls(&home, "claude");
    assert_eq!(calls.len(), 6, "{calls:?}");
    for call in &calls {
        let joined = call.join(" ");
        assert!(
            !joined.contains("--scope project") && !joined.contains("-s project"),
            "a cloud install planned a project-scope call: {joined}"
        );
    }
}

#[test]
fn cloud_install_second_run_plans_nothing() {
    let home = Home::with_store("cloud-second-run");
    common::fake_claude(&home);
    let repo = cloud_repo(&home, true);
    assert_ok(&cloud_install(&home, &repo, &[]));
    mirror_claude_json(&home);
    write_instruction_files(&home, "claude-md-and-agents-md");
    clear_claude_log(&home);
    let again = cloud_install(&home, &repo, &[]);
    assert_ok(&again);
    assert!(
        home.claude_mutating_calls().is_empty(),
        "{:?}",
        home.claude_mutating_calls()
    );
    let st = state(&home);
    assert!(st.path(&["owned", "plugin_actions", "claude"]).is_some());
}

#[test]
fn cloud_dry_run_prints_the_plan_and_writes_nothing() {
    let home = Home::with_store("cloud-dry");
    common::fake_claude(&home);
    let repo = cloud_repo(&home, true);
    toolkit(&home);
    let before = snapshot(&home);
    let out = cloud_install(&home, &repo, &["--dry-run"]);
    assert_ok(&out);
    assert!(out.text().contains("marketplace add"), "{}", out.text());
    assert!(
        out.text().contains("install vibe@vibe -s user"),
        "{}",
        out.text()
    );
    assert_eq!(snapshot(&home), before);
    assert!(home.claude_mutating_calls().is_empty());
}

#[test]
fn cloud_reports_a_missing_agents_block_as_a_note() {
    let note = "no vibe instructions block in AGENTS.md";
    let bare = Home::with_store("cloud-note-bare");
    common::fake_claude(&bare);
    let repo = cloud_repo(&bare, false);
    let out = cloud_install(&bare, &repo, &[]);
    assert_ok(&out);
    assert!(out.text().contains(note), "{}", out.text());
    assert!(out.text().contains("--local"), "{}", out.text());
    let ready = Home::with_store("cloud-note-block");
    common::fake_claude(&ready);
    let repo = cloud_repo(&ready, true);
    let out = cloud_install(&ready, &repo, &[]);
    assert_ok(&out);
    assert!(!out.text().contains(note), "{}", out.text());
}

// cloud-install/8: `--claude-cloud` sets instructionFiles at user scope through the host CLI.
const IF_VALUE: &str = "claude-md-and-agents-md";
const IF_KEY: &str = "claude:instructionFiles";

fn configure_calls(home: &Home) -> Vec<Vec<String>> {
    plugin_calls(home, "claude")
        .into_iter()
        .filter(|c| c.first().is_some_and(|a| a == "configure"))
        .collect()
}

fn owned_setting(home: &Home) -> Option<Value> {
    state(home).path(&["owned", "settings", IF_KEY]).cloned()
}

#[test]
fn cloud_runs_plugin_configure_with_the_value_on_stdin() {
    let home = Home::with_store("cloud-configure");
    common::fake_claude_with_stdin(&home);
    let repo = cloud_repo(&home, true);
    assert_ok(&cloud_install(&home, &repo, &[]));
    assert_eq!(
        configure_calls(&home),
        [s(&[
            "configure",
            "cc-plugin-agents-md@builtin",
            "--values-stdin"
        ])]
    );
    let stdin = home.claude_stdin();
    assert_eq!(stdin.len(), 1, "{stdin:?}");
    let sent = json::parse(&stdin[0]).unwrap();
    assert_eq!(
        sent.path(&["instructionFiles"]).and_then(Value::as_str),
        Some(IF_VALUE)
    );
    let rec = owned_setting(&home).expect("recorded in owned.settings");
    assert_eq!(
        rec.path(&["file"]).and_then(Value::as_str),
        Some(home.shown(".claude/settings.json").as_str())
    );
    assert_eq!(
        rec.path(&["pointer"]).and_then(Value::as_str),
        Some("/pluginConfigs/cc-plugin-agents-md@builtin/options/instructionFiles")
    );
    assert_eq!(rec.path(&["value"]).and_then(Value::as_str), Some(IF_VALUE));
}

fn scan_case(name: &str, repos: &[(&str, Option<&str>)]) -> Vec<Vec<String>> {
    let home = Home::with_store(name);
    common::fake_claude_with_stdin(&home);
    let work = home.path("work");
    fs::create_dir_all(&work).unwrap();
    for (dir, claude_md) in repos {
        let d = work.join(dir);
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join("AGENTS.md"),
            "<!-- vibe:instructions:start -->\nx\n<!-- vibe:instructions:end -->\n",
        )
        .unwrap();
        match claude_md {
            Some("link") => std::os::unix::fs::symlink("AGENTS.md", d.join("CLAUDE.md")).unwrap(),
            Some(text) => fs::write(d.join("CLAUDE.md"), text).unwrap(),
            None => {}
        }
    }
    assert_ok(&cloud_install(&home, &work, &[]));
    configure_calls(&home)
}

#[test]
fn cloud_sets_the_option_unless_every_scanned_repo_reaches_agents_md() {
    assert_eq!(scan_case("cloud-scan-zero", &[]).len(), 1);
    assert_eq!(
        scan_case("cloud-scan-plain", &[("a", Some("# mine\n"))]).len(),
        1
    );
    assert!(scan_case("cloud-scan-link", &[("a", Some("link"))]).is_empty());
    assert!(scan_case("cloud-scan-import", &[("a", Some("# mine\n@AGENTS.md\n"))]).is_empty());
    assert!(scan_case("cloud-scan-import-dot", &[("a", Some("@./AGENTS.md\n"))]).is_empty());
    // Two vibe repos: the checkout-parent block delivers them, so no option is set.
    assert!(
        scan_case(
            "cloud-scan-mixed",
            &[("a", Some("link")), ("b", Some("# mine\n"))]
        )
        .is_empty()
    );
}

#[test]
fn cloud_keeps_a_different_existing_value_and_notes_a_cli_refusal() {
    let home = Home::with_store("cloud-keeps");
    common::fake_claude_with_stdin(&home);
    let repo = cloud_repo(&home, true);
    write_instruction_files(&home, "claude-md");
    let out = cloud_install(&home, &repo, &[]);
    assert_ok(&out);
    assert!(configure_calls(&home).is_empty());
    assert!(
        out.text().contains("instructionFiles") && out.text().contains("kept"),
        "{}",
        out.text()
    );
    assert!(owned_setting(&home).is_none());
    assert!(home.read(".claude/settings.json").contains("\"claude-md\""));

    let refused = Home::with_store("cloud-refused");
    common::fake_claude_with_stdin(&refused);
    let repo = cloud_repo(&refused, true);
    let out = cloud_install_env(&refused, &repo, &[], &[("FAKE_CONFIGURE_EXIT", "1")]);
    assert_ok(&out);
    assert_eq!(configure_calls(&refused).len(), 1);
    assert!(
        out.text().contains("note ") && out.text().contains("plugin configure"),
        "{}",
        out.text()
    );
    assert!(owned_setting(&refused).is_none());
}

#[test]
fn cloud_second_run_does_not_reconfigure() {
    let home = Home::with_store("cloud-no-reconfigure");
    common::fake_claude_with_stdin(&home);
    let repo = cloud_repo(&home, true);
    assert_ok(&cloud_install(&home, &repo, &[]));
    mirror_claude_json(&home);
    write_instruction_files(&home, IF_VALUE);
    clear_claude_log(&home);
    assert_ok(&cloud_install(&home, &repo, &[]));
    assert!(
        configure_calls(&home).is_empty(),
        "{:?}",
        home.claude_mutating_calls()
    );
    assert!(owned_setting(&home).is_some());
}

// cloud-install/19: the checkout-parent block (D-6, R8).
const VIBE_AGENTS: &str =
    "# repo\n<!-- vibe:instructions:start -->\nx\n<!-- vibe:instructions:end -->\n";

/// A parent `work/` (no `.git`) holding one git repo per name, each with the vibe block.
fn parent_with(home: &Home, names: &[&str]) -> std::path::PathBuf {
    let work = home.path("work");
    fs::create_dir_all(&work).unwrap();
    for n in names {
        let d = work.join(n);
        common::git::init_repo(&d);
        fs::write(d.join("AGENTS.md"), VIBE_AGENTS).unwrap();
        common::git::commit_all(&d, "agents");
    }
    work
}

fn block_record(home: &Home) -> Option<Value> {
    state(home)
        .path(&["owned", "blocks", "claude:checkout-parent"])
        .cloned()
}

fn parent_block_body(text: &str) -> String {
    let b = vibe_core::markers::find(text, vibe_core::markers::Style::Html, "store")
        .ok()
        .flatten();
    b.map(|b| b.body).unwrap_or_default()
}

#[test]
fn cloud_writes_the_parent_block_for_two_vibe_repos() {
    let home = Home::with_store("cloud-parent-two");
    common::fake_claude(&home);
    let work = parent_with(&home, &["b", "a"]);
    let out = cloud_install(&home, &work, &[]);
    assert_ok(&out);
    let text = fs::read_to_string(work.join("CLAUDE.md")).unwrap();
    assert_eq!(
        parent_block_body(&text),
        "@a/AGENTS.md\n@b/AGENTS.md\n",
        "{text}"
    );
    let rec = block_record(&home).expect("owned.blocks record");
    assert_eq!(
        rec.path(&["file"]).and_then(Value::as_str),
        Some(work.join("CLAUDE.md").display().to_string().as_str())
    );
    assert_eq!(rec.path(&["created"]), Some(&Value::Bool(true)));
    assert!(
        rec.path(&["hash"])
            .and_then(Value::as_str)
            .is_some_and(|h| !h.is_empty())
    );
    for n in ["a", "b"] {
        assert_eq!(
            common::git::git(&work.join(n), &["status", "--porcelain"]),
            ""
        );
    }
}

#[test]
fn parent_block_scan_matrix() {
    let case = |name: &str, build: &dyn Fn(&Home) -> std::path::PathBuf| {
        let home = Home::with_store(name);
        common::fake_claude(&home);
        let cwd = build(&home);
        assert_ok(&cloud_install(&home, &cwd, &[]));
        assert!(!cwd.join("CLAUDE.md").exists(), "{name}");
        assert!(block_record(&home).is_none(), "{name}");
    };
    case("parent-zero", &|h| parent_with(h, &[]));
    case("parent-one", &|h| parent_with(h, &["a"]));
    case("parent-in-repo", &|h| {
        let work = parent_with(h, &["a", "b"]);
        work.join("a")
    });
    case("parent-ancestor-git", &|h| {
        let top = h.path("top");
        common::git::init_repo(&top);
        let sub = top.join("sub");
        for n in ["a", "b"] {
            fs::create_dir_all(sub.join(n)).unwrap();
            fs::write(sub.join(n).join("AGENTS.md"), VIBE_AGENTS).unwrap();
        }
        sub
    });
    case("parent-ancestor-vibe", &|h| {
        let top = h.path("top");
        fs::create_dir_all(top.join(".vibe")).unwrap();
        let sub = top.join("sub");
        for n in ["a", "b"] {
            fs::create_dir_all(sub.join(n)).unwrap();
            fs::write(sub.join(n).join("AGENTS.md"), VIBE_AGENTS).unwrap();
        }
        sub
    });
}

#[test]
fn parent_block_skips_names_outside_the_import_charset_with_a_note() {
    let home = Home::with_store("cloud-parent-charset");
    common::fake_claude(&home);
    let work = parent_with(&home, &["my repo", "a", "b"]);
    let out = cloud_install(&home, &work, &[]);
    assert_ok(&out);
    let text = fs::read_to_string(work.join("CLAUDE.md")).unwrap();
    assert_eq!(
        parent_block_body(&text),
        "@a/AGENTS.md\n@b/AGENTS.md\n",
        "{text}"
    );
    assert!(out.text().contains("my repo"), "{}", out.text());
}

#[test]
fn parent_block_rerun_is_a_noop_and_a_failed_condition_removes_it() {
    let home = Home::with_store("cloud-parent-rerun");
    common::fake_claude(&home);
    let work = parent_with(&home, &["a", "b"]);
    assert_ok(&cloud_install(&home, &work, &[]));
    let first = fs::read(work.join("CLAUDE.md")).unwrap();
    let rec = block_record(&home);
    assert_ok(&cloud_install(&home, &work, &[]));
    assert_eq!(fs::read(work.join("CLAUDE.md")).unwrap(), first);
    assert_eq!(block_record(&home), rec);
    // One repo loses its block: the condition fails and vibe's own block goes.
    fs::write(work.join("b/AGENTS.md"), "# plain\n").unwrap();
    assert_ok(&cloud_install(&home, &work, &[]));
    assert!(!work.join("CLAUDE.md").exists());
    assert!(block_record(&home).is_none());
}

#[test]
fn parent_block_keeps_text_outside_the_markers_and_refuses_a_symlink() {
    let home = Home::with_store("cloud-parent-keep");
    common::fake_claude(&home);
    let work = parent_with(&home, &["a", "b"]);
    fs::write(work.join("CLAUDE.md"), "# mine\n\ntail\n").unwrap();
    assert_ok(&cloud_install(&home, &work, &[]));
    let text = fs::read_to_string(work.join("CLAUDE.md")).unwrap();
    assert!(text.starts_with("# mine\n\n"), "{text}");
    assert_eq!(parent_block_body(&text), "@a/AGENTS.md\n@b/AGENTS.md\n");
    assert_eq!(
        block_record(&home).unwrap().path(&["created"]),
        Some(&Value::Bool(false))
    );
    fs::write(work.join("b/AGENTS.md"), "# plain\n").unwrap();
    assert_ok(&cloud_install(&home, &work, &[]));
    let after = fs::read_to_string(work.join("CLAUDE.md")).unwrap();
    assert!(
        after.starts_with("# mine\n\n") && after.contains("tail"),
        "{after}"
    );
    assert!(!after.contains("@a/AGENTS.md"), "{after}");

    // A symlinked and a non-UTF-8 CLAUDE.md are refused and left as they were.
    for (name, make) in [("link", 0), ("binary", 1)] {
        let home = Home::with_store(&format!("cloud-parent-refuse-{name}"));
        common::fake_claude(&home);
        let work = parent_with(&home, &["a", "b"]);
        let outside = home.path("outside.md");
        fs::write(&outside, "# elsewhere\n").unwrap();
        if make == 0 {
            std::os::unix::fs::symlink(&outside, work.join("CLAUDE.md")).unwrap();
        } else {
            fs::write(work.join("CLAUDE.md"), [0xff, 0xfe, 0x00]).unwrap();
        }
        let out = cloud_install(&home, &work, &[]);
        assert_ne!(out.code, 0, "{name}: {}", out.text());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "# elsewhere\n");
        if make == 1 {
            assert_eq!(
                fs::read(work.join("CLAUDE.md")).unwrap(),
                [0xff, 0xfe, 0x00]
            );
        }
        assert!(block_record(&home).is_none(), "{name}");
    }
}

#[test]
fn parent_block_dry_run_prints_the_plan_only() {
    let home = Home::with_store("cloud-parent-dry");
    common::fake_claude(&home);
    let work = parent_with(&home, &["a", "b"]);
    toolkit(&home);
    let out = cloud_install(&home, &work, &["--dry-run"]);
    assert_ok(&out);
    let shown = work.join("CLAUDE.md").display().to_string();
    assert!(out.text().contains(&shown), "{}", out.text());
    assert!(!work.join("CLAUDE.md").exists());
}

// cloud-install/19 follow-up: the parent block replaces the user-scope option.
#[test]
fn parent_block_run_sets_no_instruction_files_option() {
    let home = Home::with_store("cloud-parent-no-option");
    common::fake_claude_with_stdin(&home);
    let work = parent_with(&home, &["a", "b"]);
    fs::write(work.join("a/CLAUDE.md"), "# plain\n").unwrap();
    assert_ok(&cloud_install(&home, &work, &[]));
    assert!(work.join("CLAUDE.md").is_file());
    assert!(
        configure_calls(&home).is_empty(),
        "{:?}",
        home.claude_mutating_calls()
    );
    assert!(owned_setting(&home).is_none());
    // Doctor sees no double load: parent block and no option.
    let out = home.vibe_in(&work.join("a"), &["doctor"], &[]);
    assert!(
        !out.text().contains("instructions-double-load"),
        "{}",
        out.text()
    );
}

#[test]
fn parent_block_run_reverses_a_recorded_option() {
    let home = Home::with_store("cloud-parent-reverse-option");
    common::fake_claude_with_stdin(&home);
    let work = parent_with(&home, &["a"]);
    assert_ok(&cloud_install(&home, &work, &[]));
    assert!(owned_setting(&home).is_some());
    write_instruction_files(&home, IF_VALUE);
    // A second repo appears: the block takes over and the option goes.
    let b = work.join("b");
    common::git::init_repo(&b);
    fs::write(b.join("AGENTS.md"), VIBE_AGENTS).unwrap();
    assert_ok(&cloud_install(&home, &work, &[]));
    assert!(work.join("CLAUDE.md").is_file());
    assert!(owned_setting(&home).is_none());
    assert!(
        !home
            .read(".claude/settings.json")
            .contains("instructionFiles"),
        "{}",
        home.read(".claude/settings.json")
    );
}

#[test]
fn parent_block_at_a_new_file_removes_the_old_recorded_block() {
    let home = Home::with_store("cloud-parent-moved");
    common::fake_claude(&home);
    let work = parent_with(&home, &["a", "b"]);
    assert_ok(&cloud_install(&home, &work, &[]));
    let old = work.join("CLAUDE.md");
    assert!(old.is_file());
    let other = home.path("other");
    for n in ["c", "d"] {
        let d = other.join(n);
        common::git::init_repo(&d);
        fs::write(d.join("AGENTS.md"), VIBE_AGENTS).unwrap();
    }
    assert_ok(&cloud_install(&home, &other, &[]));
    assert!(!old.exists(), "the old block file vibe created is gone");
    let text = fs::read_to_string(other.join("CLAUDE.md")).unwrap();
    assert_eq!(parent_block_body(&text), "@c/AGENTS.md\n@d/AGENTS.md\n");
    let rec = block_record(&home).unwrap();
    assert_eq!(
        rec.path(&["file"]).and_then(Value::as_str),
        Some(other.join("CLAUDE.md").display().to_string().as_str())
    );
    assert!(
        state(&home)
            .path(&["targets", "claude:checkout-parent"])
            .is_some()
    );
}

// tooling-skill-reliability/1: host results reflect the actual install and repeat.
#[test]
fn install_reports_per_host_changes_and_failures() {
    let home = store_home("host-results");
    common::fake_host(&home, "codex");
    let kit = toolkit(&home);
    let first = install(&home, &kit, &["--codex"]);
    assert_ok(&first);
    assert!(
        first.text().contains("host codex updated"),
        "{}",
        first.text()
    );
    let repeat = install(&home, &kit, &["--codex"]);
    assert_ok(&repeat);
    assert!(
        repeat.text().contains("host codex already configured"),
        "{}",
        repeat.text()
    );
    let mixed = install(&home, &kit, &["--codex", "--claude"]);
    assert_eq!(mixed.code, 1);
    assert!(
        mixed.text().contains("host codex already configured"),
        "{}",
        mixed.text()
    );
    assert!(
        mixed.text().contains("host claude failed"),
        "{}",
        mixed.text()
    );
}

// tooling-skill-reliability/1: a repaired shared skill link counts for its selected host.
#[test]
fn host_result_counts_link_only_repair() {
    let home = store_home("host-link-repair");
    common::fake_host(&home, "codex");
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--codex"]));
    fs::remove_file(home.path(".agents/skills/config")).unwrap();
    let repaired = install(&home, &kit, &["--codex"]);
    assert_ok(&repaired);
    assert!(
        repaired.text().contains("host codex updated"),
        "{}",
        repaired.text()
    );
}

// tooling-skill-reliability/1: Claude MCP errors are attributed to Claude.
#[test]
fn host_result_reports_non_plugin_cli_failure() {
    let home = store_home("host-mcp-failure");
    home.write_exec(
        "bin/claude",
        "#!/bin/sh\nif [ \"$1\" = mcp ]; then exit 1; fi\nexit 0\n",
    );
    let kit = toolkit(&home);
    let out = install(&home, &kit, &["--claude"]);
    assert_ne!(out.code, 0, "{}", out.text());
    assert!(out.text().contains("host claude failed"), "{}", out.text());
}

fn assert_omp_standalone(home: &Home) {
    let packaged = home.path(&format!(
        ".local/share/vibe/plugins/{}/omp/skills",
        env!("CARGO_PKG_VERSION")
    ));
    for name in ["vibe", "flow", "spec", "review", "task", "config"] {
        assert!(packaged.join(name).join("SKILL.md").is_file(), "{name}");
        assert!(
            !home.path(&format!(".agents/skills/{name}")).exists(),
            "{name}"
        );
    }
}

#[cfg(unix)]
#[test]
fn tooling_skill_reliability_6_omp_refresh_retries_after_failure() {
    let home = store_home("omp-refresh-retry");
    common::fake_host(&home, "omp");
    let kit = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.agents/skills");
    let kit = fs::canonicalize(kit).unwrap();
    let no_toolkit = non_toolkit(&home);
    assert_ok(&home.vibe(
        &[
            "install",
            "--yes",
            "--omp",
            "--no-plugins",
            "--toolkit",
            no_toolkit.to_str().unwrap(),
        ],
        &[],
    ));
    assert_omp_standalone(&home);
    let args = [
        "install",
        "--yes",
        "--omp",
        "--no-plugins",
        "--toolkit",
        kit.to_str().unwrap(),
    ];
    let failed = home.vibe(&args, &[("FAKE_FAIL_MATCH", "--force")]);
    assert_ne!(failed.code, 0, "{}", failed.text());
    assert!(failed.stderr.contains("omp refresh"), "{}", failed.stderr);
    assert_ok(&home.vibe(&args, &[]));
    let calls = plugin_calls(&home, "omp");
    let refreshes = calls
        .iter()
        .filter(|args| args.iter().any(|arg| arg == "--force"))
        .count();
    assert_eq!(refreshes, 2, "{calls:?}");
    assert_ok(&home.vibe(&args, &[]));
    let after = plugin_calls(&home, "omp");
    assert_eq!(
        after
            .iter()
            .filter(|args| args.iter().any(|arg| arg == "--force"))
            .count(),
        2,
        "{after:?}"
    );
}

#[cfg(unix)]
#[test]
fn tooling_skill_reliability_6_partial_scope_failure_keeps_hub_for_retry() {
    let home = store_home("omp-refresh-scopes");
    common::fake_host(&home, "omp");
    let project = repo(&home);
    let no_toolkit = non_toolkit(&home);
    assert_ok(&home.vibe(
        &[
            "install",
            "--yes",
            "--omp",
            "--no-plugins",
            "--toolkit",
            no_toolkit.to_str().unwrap(),
        ],
        &[],
    ));
    assert_omp_standalone(&home);
    assert_ok(&home.vibe(
        &[
            "install",
            "--yes",
            "--omp",
            "--no-plugins",
            "--toolkit",
            no_toolkit.to_str().unwrap(),
            "--local",
            project.to_str().unwrap(),
        ],
        &[],
    ));
    assert_omp_standalone(&home);
    let shim = home.path("bin/omp");
    let body = fs::read_to_string(&shim).unwrap();
    let body = body.replacen("#!/bin/sh\n", "#!/bin/sh\ncase \" $* \" in *\" --scope project --force \"*) if [ -n \"$FAIL_PROJECT_REFRESH\" ]; then exit 1; fi;; esac\n", 1);
    fs::write(&shim, body).unwrap();
    let kit = fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.agents/skills"))
        .unwrap();
    let args = [
        "install",
        "--yes",
        "--omp",
        "--no-plugins",
        "--toolkit",
        kit.to_str().unwrap(),
    ];
    let failed = home.vibe(&args, &[("FAIL_PROJECT_REFRESH", "1")]);
    assert_ne!(failed.code, 0, "{}", failed.text());
    assert!(failed.stderr.contains("omp refresh"), "{}", failed.stderr);
    for skill in ["vibe", "flow", "spec", "review", "task", "config"] {
        assert!(
            home.path(&format!(".agents/skills/{skill}/SKILL.md"))
                .is_file(),
            "{skill}"
        );
    }
    let recorded = state(&home);
    assert!(
        recorded
            .path(&["owned", "links"])
            .unwrap()
            .as_array()
            .unwrap()
            .len()
            >= 6
    );
    assert_ok(&home.vibe(&args, &[]));
}

#[cfg(unix)]
#[test]
fn tooling_skill_reliability_6_stale_omp_scope_does_not_block_codex() {
    let home = store_home("omp-stale-scope");
    common::fake_host(&home, "omp");
    common::fake_host(&home, "codex");
    let project = repo(&home);
    assert_ok(&home.vibe(
        &[
            "install",
            "--yes",
            "--omp",
            "--no-plugins",
            "--local",
            project.to_str().unwrap(),
        ],
        &[],
    ));
    fs::remove_dir_all(&project).unwrap();
    let kit = fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.agents/skills"))
        .unwrap();
    let out = home.vibe(
        &[
            "install",
            "--yes",
            "--codex",
            "--no-plugins",
            "--toolkit",
            kit.to_str().unwrap(),
        ],
        &[],
    );
    assert_ok(&out);
    assert!(out.text().contains("omp refresh pending"), "{}", out.text());
    assert!(
        plugin_calls(&home, "codex")
            .iter()
            .any(|args| args.first().is_some_and(|arg| arg == "add"))
    );
}

#[cfg(unix)]
#[test]
fn tooling_skill_reliability_6_sync_refreshes_omp_when_hub_sources_change() {
    let home = store_home("omp-sync-layout");
    common::fake_host(&home, "omp");
    let kit = fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.agents/skills"))
        .unwrap();
    assert_ok(&home.vibe(
        &[
            "install",
            "--yes",
            "--omp",
            "--no-plugins",
            "--toolkit",
            kit.to_str().unwrap(),
        ],
        &[],
    ));
    let store_file = home.path(".config/vibe/store.json");
    let mut store: serde_json::Value =
        serde_json::from_slice(&fs::read(&store_file).unwrap()).unwrap();
    store["skills"]["sources"] = serde_json::json!([]);
    fs::write(&store_file, serde_json::to_vec_pretty(&store).unwrap()).unwrap();
    let calls = plugin_calls(&home, "omp").len();
    assert_ok(&home.vibe(&["config", "sync", "--dry-run"], &[]));
    assert_eq!(plugin_calls(&home, "omp").len(), calls);
    assert_ok(&home.vibe(&["config", "sync"], &[]));
    let packaged = home.path(&format!(
        ".local/share/vibe/plugins/{}/omp/skills",
        env!("CARGO_PKG_VERSION")
    ));
    for name in ["vibe", "flow", "spec", "review", "task", "config"] {
        assert!(!home.path(&format!(".agents/skills/{name}")).exists());
        assert!(packaged.join(name).join("SKILL.md").is_file());
    }
    assert!(
        plugin_calls(&home, "omp")
            .iter()
            .any(|args| args.iter().any(|arg| arg == "--force"))
    );
    store["skills"]["sources"] = serde_json::json!([kit]);
    fs::write(&store_file, serde_json::to_vec_pretty(&store).unwrap()).unwrap();
    assert_ok(&home.vibe(&["config", "sync"], &[]));
    for name in ["vibe", "flow", "spec", "review", "task", "config"] {
        assert!(
            home.path(&format!(".agents/skills/{name}/SKILL.md"))
                .is_file()
        );
        assert!(!packaged.join(name).join("SKILL.md").exists());
    }
}

#[cfg(unix)]
#[test]
fn tooling_skill_reliability_6_sync_refresh_failure_retains_hub() {
    let home = store_home("omp-sync-failure");
    common::fake_host(&home, "omp");
    let kit = fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.agents/skills"))
        .unwrap();
    assert_ok(&home.vibe(
        &[
            "install",
            "--yes",
            "--omp",
            "--no-plugins",
            "--toolkit",
            kit.to_str().unwrap(),
        ],
        &[],
    ));
    let store_file = home.path(".config/vibe/store.json");
    let mut store: serde_json::Value =
        serde_json::from_slice(&fs::read(&store_file).unwrap()).unwrap();
    store["skills"]["sources"] = serde_json::json!([]);
    fs::write(&store_file, serde_json::to_vec_pretty(&store).unwrap()).unwrap();
    let failed = home.vibe(&["config", "sync"], &[("FAKE_FAIL_MATCH", "--force")]);
    assert_ne!(failed.code, 0, "{}", failed.text());
    for name in ["vibe", "flow", "spec", "review", "task", "config"] {
        let link = home.path(&format!(".agents/skills/{name}"));
        assert!(
            !failed
                .text()
                .contains(&format!("unlinked {}", link.display())),
            "{}",
            failed.text()
        );
        assert!(
            home.path(&format!(".agents/skills/{name}/SKILL.md"))
                .is_file(),
            "{name}"
        );
    }
    assert_ok(&home.vibe(&["config", "sync"], &[]));
    for name in ["vibe", "flow", "spec", "review", "task", "config"] {
        assert!(
            !home.path(&format!(".agents/skills/{name}")).exists(),
            "{name}"
        );
    }
}

#[cfg(unix)]
#[test]
fn tooling_skill_reliability_6_hook_defers_omp_sensitive_hub_changes() {
    let home = store_home("omp-hook-defer");
    common::fake_host(&home, "omp");
    let kit = fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.agents/skills"))
        .unwrap();
    assert_ok(&home.vibe(
        &[
            "install",
            "--yes",
            "--omp",
            "--no-plugins",
            "--toolkit",
            kit.to_str().unwrap(),
        ],
        &[],
    ));
    let store_file = home.path(".config/vibe/store.json");
    let mut store: serde_json::Value =
        serde_json::from_slice(&fs::read(&store_file).unwrap()).unwrap();
    store["skills"]["sources"] = serde_json::json!([]);
    fs::write(&store_file, serde_json::to_vec_pretty(&store).unwrap()).unwrap();
    let before = plugin_calls(&home, "omp").len();
    let out = home.vibe(&["hook", "session-start", "--harness", "omp"], &[]);
    assert_ok(&out);
    assert!(out.text().contains("vibe config sync"), "{}", out.text());
    assert!(home.path(".agents/skills/vibe/SKILL.md").is_file());
    assert_eq!(plugin_calls(&home, "omp").len(), before);
    assert_ok(&home.vibe(&["config", "sync"], &[]));
    assert!(!home.path(".agents/skills/vibe").exists());
}
