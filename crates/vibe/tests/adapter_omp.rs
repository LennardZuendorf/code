#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The OMP adapter: the instructions block in `~/.omp/agent/AGENTS.md` and the owned keys of
//! `~/.omp/agent/mcp.json`. The plugin itself goes through `omp plugin` (see `cmd_install`).
mod common;
use common::Home;
use std::path::Path;
use vibe::adapters::{Ctx, Mode, omp, skill_dirs};
use vibe::exec::apply;
use vibe::paths::{Harness, Paths};
use vibe::plan::Projection;
use vibe::state::State;
use vibe::store;
use vibe_core::dirs::Env;
use vibe_core::json;

const BIN: &str = "/opt/vibe/bin/vibe";
const RULES: &str = "# Global rules\n\nUse the shared tools.\n";
const MCP: &str = r#"{"mcpServers":{
  "local":{"type":"stdio","command":"npx","args":["-y","${VIBE_PKG}"],"env":{"TOKEN":"${VIBE_TOKEN}"}},
  "off":{"type":"stdio","command":"x","enabled":false},
  "claude-only":{"command":"c","harnesses":["claude"]}}}"#;

fn paths(home: &Home) -> Paths {
    let vars = [("HOME".to_string(), home.dir.to_string_lossy().into_owned())];
    Paths::from_env(&Env::new(vars, false)).unwrap()
}

fn with<T>(home: &Home, state: &State, f: impl FnOnce(&Ctx) -> T) -> T {
    let paths = paths(home);
    let store = store::load(&paths).unwrap();
    let ctx = Ctx {
        paths: &paths,
        store: &store,
        state,
        vibe_bin: Path::new(BIN),
        mode: Mode::Sync,
        harnesses: &[Harness::Omp],
    };
    f(&ctx)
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

#[test]
fn omp_projects_instructions_and_mcp_into_its_agent_dir() {
    let home = Home::real_shaped("omp-project");
    home.write(".config/vibe/AGENTS.md", RULES);
    home.write_json(".config/vibe/mcp.json", MCP);
    let state = run(
        &home,
        with(&home, &State::default(), |c| omp::project(c, Harness::Omp)),
        State::default(),
    );
    assert!(
        home.read(".omp/agent/AGENTS.md")
            .contains("Use the shared tools.")
    );
    let doc = json::parse(&home.read(".omp/agent/mcp.json")).unwrap();
    let servers = doc.path(&["mcpServers"]).unwrap().as_object().unwrap();
    let names: Vec<&str> = servers.keys().collect();
    assert_eq!(names, ["local", "off"]);
    // OMP expands `${VAR}` itself, so placeholders stay; a disabled server is `enabled: false`.
    let local = servers.get("local").unwrap();
    assert_eq!(
        local.path(&["args"]).unwrap().as_array().unwrap()[1].as_str(),
        Some("${VIBE_PKG}")
    );
    assert_eq!(
        local.path(&["env", "TOKEN"]).and_then(|v| v.as_str()),
        Some("${VIBE_TOKEN}")
    );
    assert_eq!(
        servers
            .get("off")
            .unwrap()
            .path(&["enabled"])
            .and_then(|v| v.as_bool()),
        Some(false)
    );
    assert_eq!(state.owned.mcp_names.get("omp").map(Vec::len), Some(2));
    // Idempotent.
    let again = with(&home, &state, |c| omp::project(c, Harness::Omp));
    assert!(again.items.is_empty(), "{again:?}");
    // Uninstall removes what vibe owns and the files it created.
    let p = with(&home, &state, |c| omp::plan_uninstall(c, Harness::Omp));
    run(&home, p, state);
    assert!(!home.path(".omp/agent/mcp.json").exists());
    assert!(!home.path(".omp/agent/AGENTS.md").exists());
}

#[test]
fn omp_reads_the_shared_skills_hub() {
    let home = Home::new("omp-skills");
    let p = paths(&home);
    let st = store::load(&p).unwrap();
    let state = State::default();
    let ctx = Ctx {
        paths: &p,
        store: &st,
        state: &state,
        vibe_bin: Path::new(BIN),
        mode: Mode::Sync,
        harnesses: &[Harness::Omp],
    };
    assert_eq!(skill_dirs(&ctx), vec![p.agents_skills.clone()]);
}
