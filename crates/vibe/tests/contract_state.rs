#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! The shapes `vibe` emits (`state.json`, `sync --json`) against the pinned contract.
mod cmd_support;
mod common;
use std::fs;

use cmd_support::{install, toolkit};
use common::Home;
use vibe::paths::Paths;
use vibe_core::dirs::Env;
use vibe_core::json::{self, Value};

fn is_hex16(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn keys(v: &Value) -> Vec<String> {
    v.as_object()
        .unwrap()
        .iter()
        .map(|(k, _)| k.to_string())
        .collect()
}

#[test]
fn installed_state_matches_contract() {
    let home = Home::real_shaped("contract-state");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    let out = install(&home, &kit, &[]);
    assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);

    let state = json::parse(&home.read(".local/state/vibe/state.json")).unwrap();
    assert!(matches!(state.path(&["v"]), Some(Value::Number(n)) if n.as_str() == "1"));
    let store_hash = state.path(&["store_hash"]).unwrap().as_str().unwrap();
    assert!(is_hex16(store_hash), "store_hash {store_hash:?}");
    if let Some(mcp_hash) = state.path(&["mcp_hash"]) {
        let mcp_hash = mcp_hash.as_str().unwrap();
        assert!(
            mcp_hash.is_empty() || is_hex16(mcp_hash),
            "mcp_hash {mcp_hash:?}"
        );
    }

    let targets = state.path(&["targets"]).unwrap();
    let target_keys = keys(targets);
    assert!(!target_keys.is_empty());
    for key in target_keys {
        let hash = targets
            .path(&[key.as_str(), "hash"])
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("targets.{key}.hash missing"));
        assert!(is_hex16(hash), "targets.{key}.hash {hash:?}");
    }

    let owned = state.path(&["owned"]).unwrap();
    let allowed = [
        "mcp",
        "hooks",
        "plugins",
        "links",
        "created",
        "plugin_actions",
        "extra_plugins",
        "omp_official_marketplace",
    ];
    for key in keys(owned) {
        assert!(allowed.contains(&key.as_str()), "unexpected owned.{key}");
    }
    // The plugin carries the hooks: no hook command is recorded, the plugin install is.
    assert!(owned.path(&["hooks", "claude"]).is_none());
    let action = owned
        .path(&["plugin_actions", "claude"])
        .expect("owned.plugin_actions.claude");
    for key in [
        "marketplace_dir",
        "marketplace",
        "plugin",
        "version",
        "vibe_bin",
        "scope",
    ] {
        assert!(
            action.path(&[key]).and_then(Value::as_str).is_some(),
            "plugin_actions.claude.{key}"
        );
    }
    assert_eq!(
        action.path(&["plugin"]).and_then(Value::as_str),
        Some("vibe@vibe")
    );
    assert!(matches!(
        action.path(&["installed"]),
        Some(Value::Bool(true))
    ));
    for link in owned.path(&["links"]).unwrap().as_array().unwrap() {
        assert!(link.path(&["path"]).and_then(Value::as_str).is_some());
        assert!(link.path(&["target"]).and_then(Value::as_str).is_some());
    }
}

#[test]
fn contract_state_fixture_loads() {
    let home = Home::new("contract-fixture");
    let vars = [("HOME".to_string(), home.dir.to_string_lossy().into_owned())];
    let paths = Paths::from_env(&Env::new(vars, false)).unwrap();
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/fixtures/vibe-store/state/valid/full.json"
    );
    fs::create_dir_all(paths.state_file().parent().unwrap()).unwrap();
    fs::copy(fixture, paths.state_file()).unwrap();
    let state = vibe::state::load(&paths).unwrap();
    assert_eq!(state.store_hash, "0123456789abcdef");
    assert_eq!(state.targets.len(), 2);
    assert_eq!(state.owned.links.len(), 1);
}

#[test]
fn sync_json_has_exactly_the_contract_keys() {
    let home = cmd_support::ready_home("contract-sync");
    let out = home.vibe(&["config", "sync", "--json"], &[]);
    assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
    let doc = json::parse(&out.text()).unwrap();
    let mut got = keys(&doc);
    got.sort();
    assert_eq!(got, ["changes", "dry_run", "failed", "notes", "v"]);
}

fn state_with_action(extra: &str) -> String {
    format!(
        r#"{{
  "v": 1,
  "store_hash": "0123456789abcdef",
  "mcp_hash": "",
  "targets": {{}},
  "owned": {{
    "mcp": {{"claude": {{}}}},
    "hooks": {{}},
    "plugins": {{}},
    "links": [],
    "created": [],
    "plugin_actions": {{
      "claude": {{
        "marketplace_dir": "/data/vibe/plugins/0.4.0",
        "marketplace": "vibe",
        "plugin": "vibe@vibe",
        "version": "0.4.0",
        "vibe_bin": "/opt/vibe/bin/vibe",
        "scope": "project:/repo",{extra}
        "installed": true
      }}
    }}
  }}
}}"#
    )
}

fn load_text(name: &str, text: &str) -> (Home, Paths, vibe::state::State) {
    let home = Home::new(name);
    let vars = [("HOME".to_string(), home.dir.to_string_lossy().into_owned())];
    let paths = Paths::from_env(&Env::new(vars, false)).unwrap();
    fs::create_dir_all(paths.state_file().parent().unwrap()).unwrap();
    fs::write(paths.state_file(), text).unwrap();
    let state = vibe::state::load(&paths).unwrap();
    (home, paths, state)
}

// cloud-install/1
#[test]
fn plugin_action_marketplace_scope_round_trips() {
    let text = state_with_action("\n        \"marketplace_scope\": \"user\",");
    let (_home, _paths, state) = load_text("contract-mscope", &text);
    let action = &state.owned.plugin_actions["claude"];
    assert_eq!(action.marketplace_scope.as_deref(), Some("user"));
    let first = json::to_pretty(&vibe::state::to_value(&state));
    assert!(first.contains("\"marketplace_scope\": \"user\""), "{first}");
    // Saved bytes load back to the same state and re-save byte-exact.
    let (_h2, _p2, again) = load_text("contract-mscope-2", &first);
    assert_eq!(again.owned.plugin_actions, state.owned.plugin_actions);
    assert_eq!(json::to_pretty(&vibe::state::to_value(&again)), first);
}

// cloud-install/1
#[test]
fn legacy_plugin_action_without_marketplace_scope_loads_as_legacy() {
    let text = state_with_action("");
    let (_home, _paths, state) = load_text("contract-mscope-legacy", &text);
    let action = &state.owned.plugin_actions["claude"];
    assert_eq!(action.marketplace_scope, None);
    // A legacy record stays legacy on save: the field is written only when present.
    let out = json::to_pretty(&vibe::state::to_value(&state));
    assert!(!out.contains("marketplace_scope"), "{out}");
}

// cloud-install/8
#[test]
fn owned_settings_round_trip_and_legacy_state_loads() {
    let legacy = state_with_action("");
    let (_h, _p, old) = load_text("contract-settings-legacy", &legacy);
    assert!(old.owned.settings.is_empty());
    assert!(!json::to_pretty(&vibe::state::to_value(&old)).contains("\"settings\""));

    let with = legacy.replace(
        "\"plugin_actions\": {",
        r#""settings": {
      "claude:instructionFiles": {
        "file": "/home/u/.claude/settings.json",
        "pointer": "/pluginConfigs/cc-plugin-agents-md@builtin/options/instructionFiles",
        "value": "claude-md-and-agents-md"
      }
    },
    "plugin_actions": {"#,
    );
    let (_h, _p, state) = load_text("contract-settings", &with);
    let rec = &state.owned.settings["claude:instructionFiles"];
    assert_eq!(rec.file, "/home/u/.claude/settings.json");
    assert_eq!(rec.value, "claude-md-and-agents-md");
    assert!(rec.pointer.ends_with("/options/instructionFiles"));
    let first = json::to_pretty(&vibe::state::to_value(&state));
    let (_h2, _p2, again) = load_text("contract-settings-2", &first);
    assert_eq!(again.owned.settings, state.owned.settings);
    assert_eq!(json::to_pretty(&vibe::state::to_value(&again)), first);
}

// cloud-install/8
#[test]
fn an_owned_settings_entry_without_its_fields_is_refused() {
    let bad = state_with_action("").replace(
        "\"plugin_actions\": {",
        r#""settings": {"claude:instructionFiles": {"file": "/x"}},
    "plugin_actions": {"#,
    );
    let home = Home::new("contract-settings-bad");
    let vars = [("HOME".to_string(), home.dir.to_string_lossy().into_owned())];
    let paths = Paths::from_env(&Env::new(vars, false)).unwrap();
    fs::create_dir_all(paths.state_file().parent().unwrap()).unwrap();
    fs::write(paths.state_file(), bad).unwrap();
    let err = vibe::state::load(&paths).unwrap_err();
    assert!(err.contains("owned.settings"), "{err}");
}

// cloud-install/18
#[test]
fn owned_blocks_round_trip_and_legacy_state_loads() {
    let legacy = state_with_action("");
    let (_h, _p, old) = load_text("contract-blocks-legacy", &legacy);
    assert!(old.owned.blocks.is_empty());
    assert!(!json::to_pretty(&vibe::state::to_value(&old)).contains("\"blocks\""));

    let with = legacy.replace(
        "\"plugin_actions\": {",
        r#""blocks": {
      "claude:checkout-parent": {
        "file": "/work/CLAUDE.md",
        "hash": "abc123",
        "created": true
      }
    },
    "plugin_actions": {"#,
    );
    let (_h, _p, state) = load_text("contract-blocks", &with);
    let rec = &state.owned.blocks["claude:checkout-parent"];
    assert_eq!(rec.file, "/work/CLAUDE.md");
    assert_eq!(rec.hash, "abc123");
    assert!(rec.created);
    let first = json::to_pretty(&vibe::state::to_value(&state));
    assert!(first.contains("\"created\": true"), "{first}");
    let (_h2, _p2, again) = load_text("contract-blocks-2", &first);
    assert_eq!(again.owned.blocks, state.owned.blocks);
    assert_eq!(json::to_pretty(&vibe::state::to_value(&again)), first);

    for bad_body in [
        r#"{"file": "/x", "hash": "h"}"#,
        r#"{"file": "/x", "created": true}"#,
        r#"{"hash": "h", "created": true}"#,
    ] {
        let bad = legacy.replace(
            "\"plugin_actions\": {",
            &format!(
                "\"blocks\": {{\"claude:checkout-parent\": {bad_body}}},\n    \"plugin_actions\": {{"
            ),
        );
        let home = Home::new("contract-blocks-bad");
        let vars = [("HOME".to_string(), home.dir.to_string_lossy().into_owned())];
        let paths = Paths::from_env(&Env::new(vars, false)).unwrap();
        fs::create_dir_all(paths.state_file().parent().unwrap()).unwrap();
        fs::write(paths.state_file(), bad).unwrap();
        let err = vibe::state::load(&paths).unwrap_err();
        assert!(err.contains("owned.blocks"), "{err}");
    }
}
