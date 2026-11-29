#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! The Hermes adapter: a marker-delimited `hooks:` block, the shared skills hub and the store's
//! MCP servers in `$HERMES_HOME/config.yaml`, merged into whatever the user already has.
mod common;
use common::Home;
use std::path::Path;
use vibe::adapters::{Ctx, Mode, hermes, plan_hook_install, plan_uninstall, skill_dirs};
use vibe::exec::apply;
use vibe::paths::{Harness, Paths, Scope};
use vibe::plan::{Note, PlanItem, Projection};
use vibe::state::State;
use vibe::store;
use vibe_core::dirs::Env;
use vibe_core::markers::{self, Style};

const BIN: &str = "/opt/vibe/bin/vibe";
const RULES: &str = "# Global rules\n\nUse the shared tools.\n";
const MCP: &str = r#"{"mcpServers":{
  "local":{"type":"stdio","command":"npx","args":["-y","${VIBE_PKG}"],"env":{"TOKEN":"${VIBE_TOKEN}"}},
  "remote":{"type":"http","url":"https://mcp.example.com/mcp","headers":{"Authorization":"Bearer ${VIBE_TOKEN}"}},
  "off":{"type":"stdio","command":"x","enabled":false},
  "claude-only":{"command":"c","harnesses":["claude"]}}}"#;

/// A config with comments, odd spacing and a user section for every key vibe touches.
const RICH: &str = "\
# My Hermes config
model:
  default: some-model   # keep me
terminal:
  cwd: .

hooks:
  # user hooks
  output_spill:
    max_chars: 20000
  pre_tool_call:
    - matcher: \"terminal\"
      command: \"/home/me/guard.sh\"
      timeout: 5

skills:
  creation_nudge_interval: 15
  external_dirs:
    - /home/shared/skills

mcp_servers:
  local:
    command: \"mine\"
  # trailing comment inside

agent:
  max_turns: 90
# end of file
";

fn paths(home: &Home) -> Paths {
    let vars = [("HOME".to_string(), home.dir.to_string_lossy().into_owned())];
    Paths::from_env(&Env::new(vars, false)).unwrap()
}

fn with<T>(home: &Home, state: &State, mode: Mode, bin: &str, f: impl FnOnce(&Ctx) -> T) -> T {
    let paths = paths(home);
    let store = store::load(&paths).unwrap();
    let ctx = Ctx {
        paths: &paths,
        store: &store,
        state,
        vibe_bin: Path::new(bin),
        mode,
        harnesses: &[Harness::Hermes],
    };
    f(&ctx)
}

fn install_plan(home: &Home, state: &State) -> Projection {
    with(home, state, Mode::Install, BIN, |c| {
        hermes::plan_install(c, &Scope::Global)
    })
}

fn run(home: &Home, p: Projection, state: State) -> State {
    let (out, state) = apply(
        &paths(home),
        p,
        state,
        false,
        "/nonexistent/vibe-test/claude",
    );
    assert!(out.failed.is_empty(), "{:?}", out.failed);
    state
}

/// The text with every vibe block removed, found by the marker owners the adapter documents.
fn strip(text: &str) -> String {
    let mut out = text.to_string();
    for owner in hermes::OWNERS {
        out = markers::remove(&out, Style::Hash, owner).unwrap();
    }
    out
}

fn count(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}

fn store_home(name: &str) -> Home {
    let home = Home::new(name);
    home.write(".config/vibe/AGENTS.md", RULES);
    home.write_json(".config/vibe/mcp.json", MCP);
    home
}

fn notes(p: &Projection) -> Vec<String> {
    p.notes.iter().map(|n| format!("{n:?}")).collect()
}

fn refused(p: &Projection) -> Vec<&str> {
    p.notes
        .iter()
        .filter_map(|n| match n {
            Note::Refused(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn hermes_block_inserted_between_markers() {
    let home = store_home("hermes-markers");
    home.write(".hermes/config.yaml", "model: test\n");
    let state = run(
        &home,
        install_plan(&home, &State::default()),
        State::default(),
    );
    let text = home.read(".hermes/config.yaml");
    // The user's bytes are untouched; every vibe section sits between its own markers.
    assert!(text.starts_with("model: test\n"), "{text}");
    assert_eq!(strip(&text), "model: test\n");
    for owner in ["hermes-hooks", "hermes-skills", "hermes-mcp"] {
        assert_eq!(
            count(&text, &format!("# vibe:{owner}:begin v=1 hash=")),
            1,
            "{owner}\n{text}"
        );
        assert_eq!(
            count(&text, &format!("# vibe:{owner}:end\n")),
            1,
            "{owner}\n{text}"
        );
    }
    // The hooks: each event runs `"<abs vibe>" hook <kind> --host hermes`.
    for (event, kind) in [
        ("pre_llm_call", "session-start"),
        ("pre_llm_call", "prompt"),
        ("pre_tool_call", "pre-tool"),
        ("post_tool_call", "post-tool"),
        ("pre_verify", "stop"),
    ] {
        let command = format!("- command: '\"{BIN}\" hook {kind} --host hermes'");
        assert_eq!(count(&text, &command), 1, "{event} {kind}\n{text}");
    }
    for key in [
        "pre_llm_call:",
        "pre_tool_call:",
        "post_tool_call:",
        "pre_verify:",
    ] {
        assert_eq!(count(&text, &format!("  {key}\n")), 1, "{key}\n{text}");
    }
    // The guard only sees the tools that edit files or run commands, and fails open (R16): a
    // moved or deleted binary must not block every call.
    assert!(
        text.contains("matcher: 'terminal|write_file|patch'"),
        "{text}"
    );
    assert!(!text.contains("fail_closed"), "{text}");
    assert!(!text.contains("failClosed"), "{text}");
    assert!(text.contains("matcher: 'write_file|patch'"), "{text}");
    // Consent is the user's: vibe never opts in on their behalf.
    assert!(!text.contains("hooks_auto_accept"), "{text}");
    assert!(!home.path(".hermes/shell-hooks-allowlist.json").exists());
    // The shared hub is a skill directory, and the store's servers follow.
    let hub = paths(&home).agents_skills.display().to_string();
    assert!(text.contains(&format!("    - '{hub}'\n")), "{text}");
    assert!(
        text.contains("mcp_servers:\n  local:\n    command: \"npx\"\n"),
        "{text}"
    );
    // YAML 1.1 reads a bare `off` as a boolean, so a name like that is quoted.
    assert!(
        text.contains("\n  \"off\":\n    command: \"x\"\n    enabled: false\n"),
        "{text}"
    );
    assert!(!text.contains("claude-only"), "{text}");
    // The state records what vibe owns.
    assert_eq!(
        state.owned.hooks.get("hermes").map(String::as_str),
        Some(format!("\"{BIN}\" hook pre-tool --host hermes").as_str())
    );
    assert_eq!(
        state.owned.mcp_names.get("hermes"),
        Some(&vec![
            "local".to_string(),
            "off".to_string(),
            "remote".to_string()
        ])
    );
    // The file was the user's, so uninstall must not remove it.
    assert!(state.owned.created.is_empty(), "{:?}", state.owned.created);
}

#[test]
fn install_says_how_to_accept_the_hooks() {
    let home = store_home("hermes-consent");
    let p = install_plan(&home, &State::default());
    let text = notes(&p).join("\n");
    assert!(text.contains("--accept-hooks"), "{text}");
    assert!(text.contains("hermes hooks list"), "{text}");
    assert!(text.contains("hook pre-tool --host hermes"), "{text}");
}

#[test]
fn existing_config_yaml_preserved() {
    let home = store_home("hermes-preserve");
    home.write(".hermes/config.yaml", RICH);
    let p = install_plan(&home, &State::default());
    assert!(refused(&p).is_empty(), "{:?}", notes(&p));
    let state = run(&home, p, State::default());
    let text = home.read(".hermes/config.yaml");
    // Byte-exact outside the blocks: comments, spacing, the user's hooks and servers.
    assert_eq!(strip(&text), RICH);
    // The user's own `pre_tool_call` list gets the guard as its first item, same indentation.
    let user = "  pre_tool_call:\n# vibe:hermes-hooks-pre_tool_call:begin";
    assert!(text.contains(user), "{text}");
    assert!(
        text.contains(&format!(
            "    - command: '\"{BIN}\" hook pre-tool --host hermes'\n"
        )),
        "{text}"
    );
    assert!(text.contains("/home/me/guard.sh"), "{text}");
    // The events the user does not have go straight under `hooks:`.
    assert!(text.contains("hooks:\n# vibe:hermes-hooks:begin"), "{text}");
    // The user's `external_dirs` list gets one more item; their server of the same name wins.
    assert!(
        text.contains("  external_dirs:\n# vibe:hermes-skills:begin"),
        "{text}"
    );
    assert!(
        text.contains("mcp_servers:\n# vibe:hermes-mcp:begin"),
        "{text}"
    );
    assert_eq!(count(&text, "\n  local:\n"), 1, "{text}");
    assert!(text.contains("\n  remote:\n"), "{text}");
    assert_eq!(
        state.owned.mcp_names.get("hermes"),
        Some(&vec!["off".to_string(), "remote".to_string()])
    );
    let kept = with(&home, &state, Mode::Sync, BIN, |c| {
        hermes::project(c, Harness::Hermes)
    });
    assert!(
        notes(&kept)
            .iter()
            .any(|n| n.contains("hermes's own local")),
        "{:?}",
        notes(&kept)
    );
}

#[test]
fn hermes_second_install_noop() {
    let home = store_home("hermes-noop");
    for original in [None, Some(RICH), Some("model: x\n"), Some("model: x")] {
        if let Some(text) = original {
            home.write(".hermes/config.yaml", text);
        }
        let state = run(
            &home,
            install_plan(&home, &State::default()),
            State::default(),
        );
        let before = home.read(".hermes/config.yaml");
        let again = install_plan(&home, &state);
        assert!(again.items.is_empty(), "{:?}", again.items);
        let synced = with(&home, &state, Mode::Sync, BIN, |c| {
            hermes::project(c, Harness::Hermes)
        });
        assert!(synced.items.is_empty(), "{:?}", synced.items);
        assert_eq!(home.read(".hermes/config.yaml"), before);
        let p = with(&home, &state, Mode::Sync, BIN, |c| {
            plan_uninstall(c, Harness::Hermes)
        });
        run(&home, p, state);
        let _ = std::fs::remove_file(home.path(".hermes/config.yaml"));
    }
}

#[test]
fn hermes_local_falls_back_to_global_with_note() {
    let home = store_home("hermes-local");
    let repo = home.path("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let p = with(&home, &State::default(), Mode::Install, BIN, |c| {
        hermes::plan_install(c, &Scope::Local(repo.clone()))
    });
    let text = notes(&p).join("\n");
    assert!(text.contains("no project scope"), "{text}");
    assert!(text.contains("global"), "{text}");
    run(&home, p, State::default());
    // The hooks went to the profile's config; the repository is untouched.
    assert!(
        home.read(".hermes/config.yaml")
            .contains("hook pre-tool --host hermes")
    );
    assert!(!repo.join(".hermes").exists());
    assert_eq!(std::fs::read_dir(&repo).unwrap().count(), 1);
}

#[test]
fn install_rewrites_the_commands_when_the_binary_moves() {
    let home = store_home("hermes-moved");
    let state = run(
        &home,
        install_plan(&home, &State::default()),
        State::default(),
    );
    let moved = "/usr/local/bin/vibe";
    let p = with(&home, &state, Mode::Install, moved, |c| {
        hermes::plan_install(c, &Scope::Global)
    });
    let state = run(&home, p, state);
    let text = home.read(".hermes/config.yaml");
    assert_eq!(count(&text, BIN), 0, "{text}");
    assert_eq!(count(&text, &format!("\"{moved}\" hook ")), 5, "{text}");
    assert_eq!(
        state.owned.hooks.get("hermes").map(String::as_str),
        Some(format!("\"{moved}\" hook pre-tool --host hermes").as_str())
    );
}

#[test]
fn sync_projects_skills_and_mcp_but_never_adds_hooks() {
    let home = store_home("hermes-sync");
    home.write(
        ".config/vibe/skills/a/SKILL.md",
        "---\nname: a\ndescription: Skill a.\n---\n",
    );
    let p = with(&home, &State::default(), Mode::Sync, BIN, |c| {
        hermes::project(c, Harness::Hermes)
    });
    let state = run(&home, p, State::default());
    let text = home.read(".hermes/config.yaml");
    assert!(text.contains("hermes-skills"), "{text}");
    assert!(text.contains("hermes-mcp"), "{text}");
    assert!(!text.contains("hook pre-tool"), "{text}");
    assert!(!text.contains("\nhooks:"), "{text}");
    // Once installed, a sync keeps the hooks current instead of dropping them.
    let state = run(&home, install_plan(&home, &state), state);
    let moved = "/usr/local/bin/vibe";
    let p = with(&home, &state, Mode::Sync, moved, |c| {
        hermes::project(c, Harness::Hermes)
    });
    run(&home, p, state);
    let text = home.read(".hermes/config.yaml");
    assert_eq!(count(&text, &format!("\"{moved}\" hook ")), 5, "{text}");
}

#[test]
fn the_install_run_has_one_writer_for_config_yaml() {
    // `vibe install` plans the install and the store projection in one run: two plans for one
    // file would each start from the same original bytes and the second write would win.
    let home = store_home("hermes-one-writer");
    let mut all = Projection::default();
    all.merge(install_plan(&home, &State::default()));
    all.merge(with(&home, &State::default(), Mode::Install, BIN, |c| {
        hermes::project(c, Harness::Hermes)
    }));
    let writes = all
        .items
        .iter()
        .filter(|i| matches!(i, PlanItem::FileWrite { .. }))
        .count();
    assert_eq!(writes, 1, "{:?}", all.items);
}

#[test]
fn hermes_adapter_reads_the_shared_skills_hub() {
    let home = Home::new("hermes-skills-hub");
    let p = paths(&home);
    let st = store::load(&p).unwrap();
    let state = State::default();
    let ctx = Ctx {
        paths: &p,
        store: &st,
        state: &state,
        vibe_bin: Path::new(BIN),
        mode: Mode::Sync,
        harnesses: &[Harness::Hermes],
    };
    assert_eq!(skill_dirs(&ctx), vec![p.agents_skills.clone()]);
}

#[test]
fn an_external_dir_already_listed_is_left_alone() {
    let home = store_home("hermes-listed");
    let hub = paths(&home).agents_skills.display().to_string();
    for entry in [
        hub.clone(),
        "~/.agents/skills".to_string(),
        format!("\"{hub}/\""),
    ] {
        let original = format!("skills:\n  external_dirs:\n    - {entry}\n");
        home.write(".hermes/config.yaml", &original);
        let p = install_plan(&home, &State::default());
        run(&home, p, State::default());
        let text = home.read(".hermes/config.yaml");
        assert!(!text.contains("hermes-skills"), "{entry}\n{text}");
        assert_eq!(strip(&text), original);
    }
}

#[test]
fn a_config_without_a_skills_list_gets_one_under_the_users_skills_key() {
    let home = store_home("hermes-skills-key");
    let original = "skills:\n    creation_nudge_interval: 15\n";
    home.write(".hermes/config.yaml", original);
    run(
        &home,
        install_plan(&home, &State::default()),
        State::default(),
    );
    let text = home.read(".hermes/config.yaml");
    assert_eq!(strip(&text), original);
    // The user's own indentation (four spaces) is followed.
    let hub = paths(&home).agents_skills.display().to_string();
    assert!(
        text.contains("skills:\n# vibe:hermes-skills:begin v=1 hash="),
        "{text}"
    );
    assert!(
        text.contains(&format!("    external_dirs:\n        - '{hub}'\n")),
        "{text}"
    );
}

#[test]
fn uninstall_restores_every_original_byte() {
    for (n, original) in [
        None,
        Some("model: x\n"),
        Some("model: x"),
        Some("model: x\n\n"),
        Some("model: x\r\nskills:\r\n  creation_nudge_interval: 1\r\n"),
        Some(RICH),
        Some(""),
    ]
    .into_iter()
    .enumerate()
    {
        let home = store_home(&format!("hermes-uninstall-{n}"));
        if let Some(text) = original {
            home.write(".hermes/config.yaml", text);
        }
        let state = run(
            &home,
            install_plan(&home, &State::default()),
            State::default(),
        );
        assert!(state.owned.hooks.contains_key("hermes"));
        let p = with(&home, &state, Mode::Sync, BIN, |c| {
            plan_uninstall(c, Harness::Hermes)
        });
        let state = run(&home, p, state);
        match original {
            None => assert!(!home.path(".hermes/config.yaml").exists(), "{n}"),
            // Text without a final newline gains one (the block needs its own line).
            Some(t) if !t.is_empty() && !t.ends_with('\n') => {
                assert_eq!(
                    home.read(".hermes/config.yaml").trim_end(),
                    t.trim_end(),
                    "{n}"
                );
            }
            Some(t) => assert_eq!(home.read(".hermes/config.yaml"), t, "{n}"),
        }
        assert!(!state.owned.hooks.contains_key("hermes"), "{n}");
        assert!(!state.owned.mcp_names.contains_key("hermes"), "{n}");
        assert!(
            state.targets.keys().all(|k| !k.starts_with("hermes")),
            "{n}"
        );
    }
}

#[test]
fn uninstall_keeps_what_the_user_or_hermes_added_after_the_blocks() {
    let home = store_home("hermes-uninstall-after");
    home.write(".hermes/config.yaml", "model: x\n");
    let state = run(
        &home,
        install_plan(&home, &State::default()),
        State::default(),
    );
    // `hermes config set` appends at the end of the file, below vibe's blocks.
    let mut text = home.read(".hermes/config.yaml");
    text.push_str("agent:\n  max_turns: 12\n");
    home.write(".hermes/config.yaml", &text);
    let p = with(&home, &state, Mode::Sync, BIN, |c| {
        plan_uninstall(c, Harness::Hermes)
    });
    run(&home, p, state);
    let left = home.read(".hermes/config.yaml");
    assert!(left.starts_with("model: x\n"), "{left}");
    assert!(left.ends_with("agent:\n  max_turns: 12\n"), "{left}");
    assert!(!left.contains("vibe"), "{left}");
}

#[test]
fn a_hand_edit_inside_a_block_is_reported_and_replaced() {
    let home = store_home("hermes-edited");
    let state = run(
        &home,
        install_plan(&home, &State::default()),
        State::default(),
    );
    let edited = home
        .read(".hermes/config.yaml")
        .replace("timeout: 10", "timeout: 99");
    home.write(".hermes/config.yaml", &edited);
    let p = install_plan(&home, &state);
    assert!(
        notes(&p)
            .iter()
            .any(|n| n.contains("edited inside the vibe block")),
        "{:?}",
        notes(&p)
    );
    run(&home, p, state);
    assert!(!home.read(".hermes/config.yaml").contains("timeout: 99"));
}

#[test]
fn yaml_vibe_cannot_merge_into_is_refused_and_left_untouched() {
    let cases = [
        ("flow style hooks", "hooks: {}\n", "hooks"),
        ("scalar hooks", "hooks: null\n", "hooks"),
        ("alias hooks", "base: &b {}\nhooks: *b\n", "hooks"),
        ("flow skills", "skills: {external_dirs: []}\n", "skills"),
        (
            "flow list",
            "skills:\n  external_dirs: []\n",
            "external_dirs",
        ),
        (
            "flow event",
            "hooks:\n  pre_tool_call: []\n",
            "pre_tool_call",
        ),
        (
            "mapping event",
            "hooks:\n  pre_verify:\n    command: x\n",
            "pre_verify",
        ),
        ("list hooks", "hooks:\n  - a\n", "hooks"),
        ("flow mcp", "mcp_servers: {}\n", "mcp_servers"),
        ("tabs", "skills:\n\tcreation_nudge_interval: 1\n", "tab"),
        (
            "document marker",
            "---\nmodel: x\n---\nhooks: {}\n",
            "document",
        ),
        ("end marker", "model: x\n...\n", "document"),
    ];
    for (name, original, why) in cases {
        let home = store_home("hermes-odd");
        home.write(".hermes/config.yaml", original);
        let p = install_plan(&home, &State::default());
        let text = refused(&p).join("\n");
        assert!(text.contains(why), "{name}: {text}");
        assert!(text.contains("hermes"), "{name}: {text}");
        assert!(p.items.is_empty(), "{name}: {:?}", p.items);
        let state = run(&home, p, State::default());
        assert!(!state.owned.hooks.contains_key("hermes"), "{name}");
        assert_eq!(home.read(".hermes/config.yaml"), original, "{name}");
    }
}

#[test]
fn unbalanced_vibe_markers_are_refused() {
    let home = store_home("hermes-markers-broken");
    let original = "model: x\n# vibe:hermes-hooks:begin v=1 hash=ab\nhooks: {}\n";
    home.write(".hermes/config.yaml", original);
    let p = install_plan(&home, &State::default());
    assert!(!refused(&p).is_empty());
    assert!(p.items.is_empty());
}

#[test]
fn a_symlinked_config_is_refused() {
    let home = store_home("hermes-symlink");
    home.write("dotfiles/config.yaml", "model: x\n");
    std::fs::create_dir_all(home.path(".hermes")).unwrap();
    std::os::unix::fs::symlink(
        home.path("dotfiles/config.yaml"),
        home.path(".hermes/config.yaml"),
    )
    .unwrap();
    let p = install_plan(&home, &State::default());
    assert!(
        refused(&p).join("\n").contains("symlink"),
        "{:?}",
        notes(&p)
    );
    assert!(p.items.is_empty());
}

#[test]
fn a_binary_path_that_cannot_be_quoted_is_refused() {
    let home = store_home("hermes-quote");
    let p = with(
        &home,
        &State::default(),
        Mode::Install,
        "/opt/v$ibe/vibe",
        |c| hermes::plan_install(c, &Scope::Global),
    );
    assert!(
        refused(&p).join("\n").contains("cannot be quoted"),
        "{:?}",
        notes(&p)
    );
    assert!(
        p.items
            .iter()
            .all(|i| !matches!(i, PlanItem::FileWrite { .. }))
    );
}

#[test]
fn sync_lists_no_hub_while_the_store_has_no_skills() {
    let home = store_home("hermes-sync-empty");
    let p = with(&home, &State::default(), Mode::Sync, BIN, |c| {
        hermes::project(c, Harness::Hermes)
    });
    run(&home, p, State::default());
    let text = home.read(".hermes/config.yaml");
    assert!(!text.contains("external_dirs"), "{text}");
    assert!(text.contains("hermes-mcp"), "{text}");
}

#[test]
fn a_store_without_servers_adds_no_mcp_block() {
    let home = Home::new("hermes-no-mcp");
    home.write(".hermes/config.yaml", "model: x\n");
    run(
        &home,
        install_plan(&home, &State::default()),
        State::default(),
    );
    let text = home.read(".hermes/config.yaml");
    assert!(!text.contains("mcp_servers"), "{text}");
}

#[test]
fn project_plans_nothing_in_install_mode() {
    let home = store_home("hermes-install-mode");
    let p = with(&home, &State::default(), Mode::Install, BIN, |c| {
        hermes::project(c, Harness::Hermes)
    });
    assert!(p.items.is_empty() && p.edits.is_empty(), "{p:?}");
}

#[test]
fn hook_install_entry_point_is_the_scope_aware_planner() {
    // The dispatcher's entry (used where no scope is known) installs globally.
    let home = store_home("hermes-dispatch");
    let p = with(&home, &State::default(), Mode::Install, BIN, |c| {
        plan_hook_install(c, Harness::Hermes)
    });
    assert!(
        p.items
            .iter()
            .any(|i| matches!(i, PlanItem::FileWrite { .. }))
    );
}

#[test]
fn hook_commands_name_every_event_for_doctor() {
    let cmds = hermes::hook_commands(Path::new(BIN)).unwrap();
    let events: Vec<&str> = cmds.iter().map(|c| c.event).collect();
    assert_eq!(
        events,
        [
            "pre_llm_call",
            "pre_llm_call",
            "pre_tool_call",
            "post_tool_call",
            "pre_verify"
        ]
    );
    assert_eq!(
        cmds[0].command,
        format!("\"{BIN}\" hook session-start --host hermes")
    );
    assert_eq!(cmds[2].matcher, Some("terminal|write_file|patch"));
}

#[test]
fn a_long_store_instructions_file_gets_a_spill_note() {
    let home = store_home("hermes-spill");
    home.write(".config/vibe/AGENTS.md", &"rule\n".repeat(3000));
    let p = install_plan(&home, &State::default());
    let text = notes(&p).join("\n");
    assert!(text.contains("10000"), "{text}");
}

#[test]
fn lists_written_at_their_keys_own_column_are_merged_into() {
    let home = store_home("hermes-compact");
    let original = "hooks:\n  pre_tool_call:\n  - command: /x/guard\n    matcher: terminal\nskills:\n  external_dirs:\n  - /h/skills\nmcp_servers:\n  a:\n    command: z\n";
    home.write(".hermes/config.yaml", original);
    let p = install_plan(&home, &State::default());
    assert!(refused(&p).is_empty(), "{:?}", notes(&p));
    run(&home, p, State::default());
    let text = home.read(".hermes/config.yaml");
    assert_eq!(strip(&text), original);
    // The items take the user's own style: dashes at the key's column.
    assert!(
        text.contains("  pre_tool_call:\n# vibe:hermes-hooks-pre_tool_call:begin v=1 hash="),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "\n  - command: '\"{BIN}\" hook pre-tool --host hermes'\n"
        )),
        "{text}"
    );
    assert!(
        text.contains("  external_dirs:\n# vibe:hermes-skills:begin v=1 hash="),
        "{text}"
    );
}
