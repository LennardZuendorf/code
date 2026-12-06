#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The `vibe` command surface.
mod common;
use common::Home;

fn command_rows(text: &str) -> Vec<&str> {
    text.split("Commands:\n")
        .nth(1)
        .unwrap()
        .lines()
        .take_while(|line| !line.trim().is_empty())
        .map(|line| line.split_whitespace().next().unwrap())
        .collect()
}

#[test]
fn top_level_help_flag_pins_the_grouped_screen() {
    let home = Home::new("help-flag");
    let long = home.vibe(&["--help"], &[]);
    let short = home.vibe(&["-h"], &[]);
    assert_eq!(long.code, 0, "{}", long.stderr);
    assert_eq!(short.code, 0, "{}", short.stderr);
    let text = long.text();
    assert_eq!(text, short.text());
    for row in [
        "SET UP   install - uninstall - doctor",
        "WORK     spec - flow - review - task",
        "CONFIG   config",
        "USAGE  vibe <command> [flags]",
    ] {
        assert!(
            text.lines().any(|l| l == row),
            "missing {row:?} in:\n{text}"
        );
    }
    assert!(!text.contains("hook"), "{text}");
    let mut grouped: Vec<&str> = text
        .lines()
        .filter_map(|l| {
            ["SET UP   ", "WORK     ", "CONFIG   "]
                .iter()
                .find_map(|label| l.strip_prefix(label))
        })
        .flat_map(|rest| rest.split(" - "))
        .collect();
    grouped.sort_unstable();
    let clap_text = home.vibe(&["help"], &[]).text();
    let mut clap: Vec<&str> = command_rows(&clap_text)
        .into_iter()
        .filter(|c| !matches!(*c, "hook" | "help"))
        .collect();
    clap.sort_unstable();
    assert_eq!(grouped, clap);
}

#[test]
fn help_lists_exact_command_tree() {
    let home = Home::new("help");
    let top = home.vibe(&["help"], &[]);
    assert_eq!(top.code, 0);
    assert_eq!(
        command_rows(&top.text()),
        [
            "config",
            "install",
            "uninstall",
            "doctor",
            "hook",
            "spec",
            "task",
            "flow",
            "review",
            "help"
        ]
    );
    let config = home.vibe(&["config", "--help"], &[]);
    assert_eq!(config.code, 0, "{}", config.stderr);
    assert_eq!(
        command_rows(&config.text()),
        ["init", "import-mcp", "status", "sync", "help"]
    );
}

#[test]
fn config_operation_help_preserves_options() {
    let home = Home::new("config-help");
    for (op, options) in [
        ("init", vec!["--instructions"]),
        ("import-mcp", vec!["<FILE>", "--keep-literals"]),
        ("status", vec!["--json"]),
        ("sync", vec!["--harness", "--dry-run", "--json"]),
    ] {
        let out = home.vibe(&["config", op, "--help"], &[]);
        assert_eq!(out.code, 0, "{op}: {}", out.stderr);
        for option in options {
            assert!(out.text().contains(option), "{op}: {option}");
        }
    }
}

#[test]
fn rejected_commands_have_no_effects() {
    let cases: &[&[&str]] = &[
        &["config"],
        &["sync"],
        &["store", "init"],
        &["store", "status"],
        &["store", "import-mcp", "input.json"],
        &["config", "install"],
        &["config", "uninstall"],
        &["config", "doctor"],
        &["config", "store"],
        &["config", "hook"],
        &["config", "unknown"],
        &["config", "sync", "--harness", "unknown"],
        &["config", "sync", "--unknown"],
    ];
    for args in cases {
        let home = Home::new("reject");
        #[cfg(unix)]
        common::fake_claude(&home);
        let out = home.vibe(args, &[]);
        assert_eq!(out.code, 2, "{args:?}: {}", out.stderr);
        if *args == ["config"] {
            assert!(out.stderr.contains("Usage:"));
        }
        assert!(!home.path(home.store_rel()).exists(), "{args:?}");
        assert!(!home.path(".local/state/vibe").exists(), "{args:?}");
        assert!(home.claude_calls().is_empty(), "{args:?}");
    }
}

#[test]
fn help_lists_flow() {
    let home = Home::new("help-flow");
    let out = home.vibe(&["--help"], &[]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.text()
            .lines()
            .any(|l| l.starts_with("WORK") && l.contains("flow")),
        "{}",
        out.text()
    );
}

#[test]
fn help_lists_task_and_flow() {
    let home = Home::new("help-task-flow");
    let out = home.vibe(&["--help"], &[]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let text = out.text();
    for cmd in ["task", "flow"] {
        assert!(
            text.lines()
                .any(|l| l.starts_with("WORK") && l.contains(cmd)),
            "`{cmd}` missing from help:\n{text}"
        );
    }
}

#[test]
fn task_help_lists_every_verb() {
    let home = Home::new("help-task");
    let out = home.vibe(&["task", "--help"], &[]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let text = out.text();
    for verb in ["start", "list", "status", "remove", "archive"] {
        assert!(
            text.lines()
                .any(|l| l.trim_start().starts_with(&format!("{verb} "))),
            "`{verb}` missing from `task --help`:\n{text}"
        );
    }
    // Every verb has a one-line description, and every flag is documented in its own help.
    for (verb, flags) in [
        (
            "start",
            vec!["--repo", "--from", "--branch", "--brief", "--brief-file"],
        ),
        ("list", vec!["--json"]),
        ("status", vec!["--json"]),
        ("remove", vec![]),
        ("archive", vec![]),
    ] {
        let help = home.vibe(&["task", verb, "--help"], &[]);
        assert_eq!(help.code, 0, "{verb}: {}", help.stderr);
        let body = help.text();
        for flag in flags {
            let line = body
                .lines()
                .find(|l| l.trim_start().starts_with(flag) || l.contains(&format!(" {flag} ")))
                .unwrap_or_else(|| panic!("{flag} missing from `task {verb} --help`:\n{body}"));
            // clap pads the flag column from its description with two or more spaces.
            let description = line
                .trim()
                .split("  ")
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .nth(1);
            assert!(
                description.is_some_and(|d| d.split_whitespace().count() >= 2),
                "{flag} has no description in `task {verb} --help`:\n{body}"
            );
        }
    }
}

#[test]
fn unknown_command_exits_2() {
    let home = Home::new("unknown");
    let out = home.vibe(&["frobnicate"], &[]);
    assert_eq!(out.code, 2, "{}", out.stderr);
}

#[test]
fn hook_without_store_exits_0_silently() {
    let home = Home::new("hook");
    let out = home.vibe(&["hook", "session-start", "--harness", "claude"], &[]);
    assert_eq!(out.code, 0);
    assert!(out.stdout.is_empty());
    assert!(out.stderr.is_empty(), "{}", out.stderr);
}

#[test]
fn fixtures_are_canonical_json_and_real_shaped() {
    let home = Home::real_shaped("fixtures");
    for rel in [
        ".claude/settings.json",
        ".claude.json",
        ".codex/hooks.json",
        ".factory/mcp.json",
        ".factory/hooks.json",
        ".config/agent-stack/mcp.json",
        ".config/opencode/opencode.json",
    ] {
        let text = home.read(rel);
        let value = vibe_core::json::parse(&text).unwrap();
        assert_eq!(
            text,
            format!("{}\n", vibe_core::json::to_pretty(&value).trim_end()),
            "{rel} is not canonical"
        );
    }
    assert!(!home.path(".factory/AGENTS.md").exists());
    assert!(
        home.read(".config/agent-stack/mcp.json")
            .contains("sk-test-FAKE")
    );
    #[cfg(unix)]
    {
        let meta = std::fs::symlink_metadata(home.path(".claude/AGENTS.md")).unwrap();
        assert!(meta.file_type().is_symlink());
        assert_eq!(
            home.read(".claude/AGENTS.md"),
            home.read(".config/opencode/AGENTS.md")
        );
        let foreign = std::fs::symlink_metadata(home.path(".claude/skills/foreign-link")).unwrap();
        assert!(foreign.file_type().is_symlink());
        assert!(home.path(".claude/skills/own-skill/SKILL.md").is_file());
    }
    let store = Home::with_store("store-fixture");
    assert!(store.path(".config/vibe/skills/a/SKILL.md").is_file());
    let mcp = vibe_core::json::parse(&store.read(".config/vibe/mcp.json")).unwrap();
    assert!(vibe_core::json::to_compact(&mcp).contains("codex-only"));
}

#[cfg(unix)]
#[test]
fn fake_claude_logs_exact_argv_and_fails_on_the_named_server() {
    let home = Home::new("fake-claude");
    let bin = common::fake_claude(&home);
    assert_eq!(bin, home.path("bin"));
    let tricky = r#"{"a":"b\\c \"d\""}"#;
    let run = |args: &[&str], fail: &str| {
        let mut cmd = std::process::Command::new(bin.join("claude"));
        cmd.args(args)
            .env("FAKE_FAIL_NAME", fail)
            .env("FAKE_EXIT", "7");
        common::status(&mut cmd).unwrap().code().unwrap()
    };
    assert_eq!(
        run(
            &["mcp", "add-json", "--scope", "user", "good name", tricky],
            "bad"
        ),
        0
    );
    assert_eq!(
        run(&["mcp", "add-json", "--scope", "user", "bad", "{}"], "bad"),
        7
    );
    assert_eq!(run(&["mcp", "remove", "--scope", "user", "bad"], "bad"), 7);
    let calls = home.claude_calls();
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert_eq!(
        calls[0],
        ["mcp", "add-json", "--scope", "user", "good name", tricky]
    );
    assert_eq!(calls[2], ["mcp", "remove", "--scope", "user", "bad"]);
}

#[cfg(unix)]
#[test]
fn default_path_reaches_the_fake_and_not_the_real_path() {
    let home = Home::new("path");
    common::fake_claude(&home);
    let out = home.vibe(&["hook", "session-start"], &[]);
    assert_eq!(out.code, 0);
    let found = std::process::Command::new("/bin/sh")
        .args(["-c", "command -v claude"])
        .env_clear()
        .env("PATH", home.path("bin"))
        .output()
        .unwrap();
    assert!(found.status.success());
    let empty = Home::new("path-empty");
    let none = std::process::Command::new("/bin/sh")
        .args(["-c", "command -v claude"])
        .env_clear()
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", empty.path("bin").display()),
        )
        .output()
        .unwrap();
    assert!(!none.status.success(), "a real claude is on /usr/bin:/bin");
}

#[test]
fn install_help_lists_host_flags_and_scope() {
    let home = Home::new("install-help");
    let out = home.vibe(&["install", "--help"], &[]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let text = out.text();
    for flag in [
        "--claude",
        "--codex",
        "--droid",
        "--opencode",
        "--hermes",
        "--omp",
        "--all",
        "--global",
        "--local",
    ] {
        assert!(text.contains(flag), "`{flag}` missing from help:\n{text}");
    }
    assert!(
        !text.contains("--harness"),
        "alias must stay hidden:\n{text}"
    );
}

#[test]
fn uninstall_and_doctor_help_list_host_and_scope_flags() {
    let home = Home::new("host-help");
    for cmd in ["uninstall", "doctor"] {
        let out = home.vibe(&[cmd, "--help"], &[]);
        assert_eq!(out.code, 0, "{}", out.stderr);
        let text = out.text();
        for flag in ["--claude", "--omp", "--all", "--local"] {
            assert!(text.contains(flag), "`{flag}` missing from {cmd}:\n{text}");
        }
    }
}

#[test]
fn global_and_local_conflict_exit_2() {
    let home = Home::new("scope-conflict");
    let out = home.vibe(&["install", "--global", "--local", "--dry-run"], &[]);
    assert_eq!(out.code, 2, "{}", out.stderr);
}

#[test]
fn config_init_and_import_forward_options() {
    let home = Home::new("config-options");
    home.write("instructions.md", "Custom rules\n");
    let init = home.vibe(
        &["config", "init", "--instructions", "instructions.md"],
        &[],
    );
    assert_eq!(init.code, 0, "{}", init.stderr);
    assert_eq!(
        home.read(&format!("{}/AGENTS.md", home.store_rel())),
        "Custom rules\n"
    );
    home.write(
        "input.json",
        r#"{"mcpServers":{"example":{"command":"example","env":{"API_TOKEN":"sk-test-secret"}}}}"#,
    );
    let import = home.vibe(
        &["config", "import-mcp", "input.json", "--keep-literals"],
        &[],
    );
    assert_eq!(import.code, 0, "{}", import.stderr);
    assert!(
        home.read(&format!("{}/mcp.json", home.store_rel()))
            .contains("sk-test-secret")
    );
}

#[test]
fn install_help_lists_cloud() {
    let home = Home::new("install-help-cloud");
    let out = home.vibe(&["install", "--help"], &[]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.text().contains("--claude-cloud"), "{}", out.text());
}

// cloud-install/26
#[test]
fn install_help_says_claude_code_on_the_web_only() {
    let home = Home::new("install-help-web-only");
    let out = home.vibe(&["install", "--help"], &[]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let text = out.text();
    assert!(text.contains("Claude Code on the web only"), "{text}");
    assert!(text.contains("not supported yet"), "{text}");
    assert!(
        !text.replace("--claude-cloud", "").contains("--cloud"),
        "the old spelling stays hidden: {text}"
    );
}

// cloud-install/15
#[test]
fn uninstall_cloud_is_an_unknown_argument() {
    let home = Home::new("uninstall-cloud");
    let out = home.vibe(&["uninstall", "--claude-cloud"], &[]);
    assert_eq!(out.code, 2, "{}\n{}", out.text(), out.stderr);
    assert!(out.stderr.contains("--claude-cloud"), "{}", out.stderr);
}
