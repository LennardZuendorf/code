#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The embedded plugin payloads and the local marketplace `materialize` writes.
mod common;
use common::Home;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use vibe::hookengine::Kind;
use vibe::paths::{Harness, Paths};
use vibe::payload::{embedded_paths, hook_events, materialize};
use vibe_core::dirs::Env;

const BIN: &str = "/opt/vi be/bin/vibe";
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn paths(home: &Home) -> Paths {
    let vars = [("HOME".to_string(), home.dir.to_string_lossy().into_owned())];
    Paths::from_env(&Env::new(vars, false)).unwrap()
}

/// Every entry under `root`: relative path -> (bytes, executable). Directories map to `None`.
/// A symlink anywhere is reported as its own entry so a test can refuse it.
#[derive(Debug, PartialEq, Eq)]
enum Entry {
    Dir,
    File { bytes: Vec<u8>, exec: bool },
    Link(PathBuf),
}

fn snapshot(root: &Path) -> BTreeMap<String, Entry> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Entry>) {
        for e in fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            // `.git` churns on its own: macOS git runs background maintenance
            // (`git maintenance --auto`) which drops `objects/maintenance.lock` between two
            // snapshots. That is git writing, not vibe, so a dry-run test must not read it as
            // a write.
            if path.file_name().is_some_and(|n| n == ".git") {
                continue;
            }
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.file_type().is_symlink() {
                out.insert(rel, Entry::Link(fs::read_link(&path).unwrap()));
            } else if meta.is_dir() {
                out.insert(rel, Entry::Dir);
                walk(root, &path, out);
            } else {
                #[cfg(unix)]
                let exec = {
                    use std::os::unix::fs::PermissionsExt;
                    meta.permissions().mode() & 0o111 != 0
                };
                #[cfg(not(unix))]
                let exec = false;
                out.insert(
                    rel,
                    Entry::File {
                        bytes: fs::read(&path).unwrap(),
                        exec,
                    },
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn materialized(name: &str) -> (Home, PathBuf) {
    let home = Home::new(name);
    let dir = materialize(&paths(&home), Path::new(BIN), VERSION).unwrap();
    (home, dir)
}

#[test]
fn materialize_is_idempotent_byte_identical() {
    let home = Home::new("payload-idem");
    let p = paths(&home);
    let dir = materialize(&p, Path::new(BIN), VERSION).unwrap();
    assert_eq!(
        dir,
        home.path(".local/share/vibe/plugins").join(VERSION),
        "the marketplace lives under the versioned plugins directory"
    );
    let first = snapshot(&dir);
    assert!(first.len() > 40, "only {} entries", first.len());

    let again = materialize(&p, Path::new(BIN), VERSION).unwrap();
    assert_eq!(again, dir);
    assert_eq!(first, snapshot(&dir), "a second run changed the tree");

    // A stale file and a stale directory from an older build are pruned back to the same tree.
    fs::write(dir.join("stale.txt"), "x").unwrap();
    fs::create_dir_all(dir.join("claude/skills/old-skill")).unwrap();
    fs::write(dir.join("claude/skills/old-skill/SKILL.md"), "x").unwrap();
    materialize(&p, Path::new(BIN), VERSION).unwrap();
    assert_eq!(first, snapshot(&dir), "stale files survived a refresh");
}

#[test]
fn a_new_version_does_not_touch_the_old_one() {
    let home = Home::new("payload-versions");
    let p = paths(&home);
    let old = materialize(&p, Path::new(BIN), "0.3.9").unwrap();
    let before = snapshot(&old);
    let new = materialize(&p, Path::new(BIN), VERSION).unwrap();
    assert_ne!(old, new);
    assert_eq!(before, snapshot(&old));
}

#[test]
fn hooks_json_commands_use_absolute_vibe_path() {
    let (_home, dir) = materialized("payload-hooks");
    for host in [Harness::Claude, Harness::Codex, Harness::Droid] {
        let root = dir.join(host.id());
        let doc = if host == Harness::Codex {
            // Codex reads hooks from the manifest it loads; the file form is shared otherwise.
            json(&root.join(".codex-plugin/plugin.json"))["hooks"].clone()
        } else {
            json(&root.join("hooks/hooks.json"))
        };
        let hooks = doc["hooks"].as_object().unwrap();
        let expected = hook_events(host);
        assert_eq!(hooks.len(), expected.len(), "{host:?}");
        for (event, kind) in expected {
            let groups = hooks[*event].as_array().unwrap();
            assert_eq!(groups.len(), 1, "{host:?} {event}");
            let commands = groups[0]["hooks"].as_array().unwrap();
            assert_eq!(commands.len(), 1);
            assert_eq!(commands[0]["type"], "command");
            assert_eq!(
                commands[0]["command"].as_str().unwrap(),
                format!("\"{BIN}\" hook {kind} --host {}", host.id()),
                "{host:?} {event}"
            );
            assert!(Kind::parse(kind).is_some(), "{kind} is a CLI event name");
        }
        // Nothing resolves through PATH or a plugin-root variable.
        let text = doc.to_string();
        assert!(!text.contains("${"), "{text}");
        assert!(!text.contains("{{"), "{text}");
    }
    let claude = json(&dir.join("claude/hooks/hooks.json"));
    assert_eq!(
        claude["hooks"]["PreToolUse"][0]["matcher"],
        "Edit|Write|MultiEdit|NotebookEdit|Bash"
    );
    assert_eq!(
        claude["hooks"]["PostToolUse"][0]["matcher"],
        "Edit|Write|MultiEdit|Agent|Task"
    );
    // Droid reports `Execute`/`Create` and does not alias `ApplyPatch`: its own names.
    let droid = json(&dir.join("droid/hooks/hooks.json"));
    assert_eq!(
        droid["hooks"]["PreToolUse"][0]["matcher"],
        "Edit|Create|ApplyPatch|Execute"
    );
    assert_eq!(
        droid["hooks"]["PostToolUse"][0]["matcher"],
        "Edit|Create|ApplyPatch"
    );
    // Codex matches `apply_patch` through its `Edit`/`Write` aliases: Claude's vocabulary.
    let codex = json(&dir.join("codex/.codex-plugin/plugin.json"));
    assert_eq!(
        codex["hooks"]["hooks"]["PreToolUse"][0]["matcher"],
        "Edit|Write|MultiEdit|NotebookEdit|Bash"
    );
    assert_eq!(
        codex["hooks"]["hooks"]["PostToolUse"][0]["matcher"],
        "Edit|Write|MultiEdit"
    );
    assert!(claude["hooks"]["Stop"][0].get("matcher").is_none());
    assert!(claude["hooks"]["SessionStart"][0].get("matcher").is_none());
    assert!(
        claude["hooks"]["UserPromptSubmit"][0]
            .get("matcher")
            .is_none()
    );
}

#[test]
fn hook_events_for_the_claude_format_hosts() {
    let claude: Vec<(&str, &str)> = hook_events(Harness::Claude).to_vec();
    assert_eq!(
        claude,
        [
            ("SessionStart", "session-start"),
            ("UserPromptSubmit", "prompt"),
            ("PreToolUse", "pre-tool"),
            ("PostToolUse", "post-tool"),
            ("Stop", "stop"),
        ]
    );
    assert_eq!(hook_events(Harness::Codex), hook_events(Harness::Claude));
    assert_eq!(hook_events(Harness::Droid), hook_events(Harness::Claude));
    // The shim and Hermes hosts wire hooks themselves (Tasks 7 and 8).
    for host in [Harness::Opencode, Harness::Omp, Harness::Hermes] {
        assert!(hook_events(host).is_empty(), "{host:?}");
    }
}

#[test]
fn materialize_refuses_unsafe_inputs() {
    let home = Home::new("payload-refuse");
    let p = paths(&home);
    for bad in ["", ".", "..", "../x", "a/b", ".hidden", "a b", "a\\b"] {
        assert!(
            materialize(&p, Path::new(BIN), bad).is_err(),
            "version {bad:?}"
        );
    }
    for bad in [
        "vibe",
        "/o\"pt/vibe",
        "/o$pt/vibe",
        "/o`pt/vibe",
        "/o\npt/vibe",
    ] {
        assert!(
            materialize(&p, Path::new(bad), VERSION).is_err(),
            "vibe path {bad:?}"
        );
    }
    assert!(
        !home.path(".local/share/vibe").exists(),
        "a refused call wrote nothing"
    );
}

#[test]
fn every_host_manifest_present() {
    let (_home, dir) = materialized("payload-manifests");
    let manifests = [
        ("claude", ".claude-plugin/plugin.json"),
        ("codex", ".codex-plugin/plugin.json"),
        ("droid", ".factory-plugin/plugin.json"),
    ];
    for (host, rel) in manifests {
        let m = json(&dir.join(host).join(rel));
        assert_eq!(m["name"], "vibe", "{host}");
        assert_eq!(m["version"], VERSION, "{host}");
        assert!(m["description"].as_str().is_some_and(|d| !d.is_empty()));
        assert!(
            !m.to_string().contains("{{"),
            "{host}: an unrendered placeholder"
        );
    }
    // Each host's own marketplace file names the plugin tree built for that host.
    for (file, tree) in [
        (".claude-plugin/marketplace.json", "claude"),
        (".agents/plugins/marketplace.json", "codex"),
        (".factory-plugin/marketplace.json", "droid"),
    ] {
        let m = json(&dir.join(file));
        assert_eq!(m["name"], "vibe", "{file}");
        let plugins = m["plugins"].as_array().unwrap();
        assert_eq!(plugins.len(), 1, "{file}");
        assert_eq!(plugins[0]["name"], "vibe", "{file}");
        // Codex spells a local source as `{source, path}`; the others as a string.
        let source = plugins[0]["source"]
            .as_str()
            .or_else(|| plugins[0]["source"]["path"].as_str())
            .unwrap();
        assert_eq!(source, format!("./{tree}"), "{file}");
        assert!(dir.join(tree).is_dir(), "{file} names a missing tree");
    }
    // The TS shims, and OMP's catalog and extension package (it prefers `.omp-plugin/`).
    assert!(dir.join("opencode/vibe.ts").is_file());
    assert!(dir.join("omp/vibe.ts").is_file());
    assert!(dir.join("omp/package.json").is_file());
    assert!(dir.join(".omp-plugin/marketplace.json").is_file());
    assert!(dir.join("claude/commands/flow.md").is_file());
    assert!(dir.join("claude/agents/spec-promoter.md").is_file());
}

#[test]
fn skills_copied_not_symlinked() {
    let (_home, dir) = materialized("payload-skills");
    let tree = snapshot(&dir);
    let links: Vec<_> = tree
        .iter()
        .filter(|(_, e)| matches!(e, Entry::Link(_)))
        .map(|(p, _)| p.as_str())
        .collect();
    assert!(links.is_empty(), "codex and droid drop symlinks: {links:?}");

    for host in ["claude", "codex", "droid"] {
        // tooling-skill-reliability/5: public paths match frontmatter.
        for (dir, name) in [
            ("flow", "flow"),
            ("vibe", "vibe"),
            ("spec", "spec"),
            ("review", "review"),
            ("task", "task"),
            ("config", "config"),
        ] {
            let skill_md = tree
                .get(&format!("{host}/skills/{dir}/SKILL.md"))
                .unwrap_or_else(|| panic!("{host}: no skills/{dir}/SKILL.md"));
            let Entry::File { bytes, .. } = skill_md else {
                panic!("{host}/{dir}: SKILL.md is not a regular file");
            };
            let text = String::from_utf8_lossy(bytes);
            assert!(text.starts_with("---\nname: "), "{host}/{dir}");
            assert!(
                text.lines().any(|l| l == format!("name: {name}")),
                "{host}/{dir}: frontmatter does not say `name: {name}`"
            );
        }
        // The retired second router is gone for good (vibe#71, vibe#183).
        for gone in ["using-spec", "spec-strategy", "spec-feature"] {
            assert!(
                !tree.contains_key(&format!("{host}/skills/{gone}/SKILL.md")),
                "{host}: retired skill {gone} still ships"
            );
        }
    }
    // The runtime files the skills read are present, byte-for-byte what the repo ships.
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (shipped, source) in [
        ("skills/flow/state-machine.json", "flow/state-machine.json"),
        (
            "skills/flow/content/policy.json",
            "flow/content/policy.json",
        ),
        ("skills/flow/SKILL.md", "flow/SKILL.md"),
        ("skills/vibe/SKILL.md", "vibe/SKILL.md"),
        ("skills/task/SKILL.md", "tasks/SKILL.md"),
        ("skills/task/README.md", "tasks/README.md"),
        ("skills/spec/SKILL.md", "spec/SKILL.md"),
        ("skills/spec/reference/setup.md", "spec/reference/setup.md"),
        (
            "skills/spec/agents/spec-health.md",
            "spec/agents/spec-health.md",
        ),
        ("skills/review/SKILL.md", "review/SKILL.md"),
        ("skills/review/README.md", "review/README.md"),
        ("skills/config/SKILL.md", "config/SKILL.md"),
    ] {
        let Some(Entry::File { bytes, .. }) = tree.get(&format!("claude/{shipped}")) else {
            panic!("claude/{shipped} missing");
        };
        assert_eq!(
            bytes,
            &fs::read(repo.join(source)).unwrap(),
            "{shipped} differs from {source}"
        );
    }
    // The scripts the spec skill still names keep their executable bit.
    #[cfg(unix)]
    for script in ["validate", "check-drift", "list-specs"] {
        let Some(Entry::File { exec, .. }) =
            tree.get(&format!("claude/skills/spec/scripts/{script}.sh"))
        else {
            panic!("spec/scripts/{script}.sh missing");
        };
        assert!(exec, "{script}.sh lost its executable bit");
    }
}

#[test]
fn the_shipped_skill_set_is_exactly_six_named_skills() {
    // The pin: the installed set is these names, no more and no fewer. A seventh skill, a
    // renamed one, or the retired second router fails here — this is not a count.
    const EXPECTED: [&str; 6] = ["config", "flow", "review", "spec", "task", "vibe"];
    let (_home, dir) = materialized("payload-skill-set");
    let tree = snapshot(&dir);
    let mut found: Vec<String> = tree
        .iter()
        .filter_map(|(path, entry)| {
            let rest = path.strip_prefix("claude/skills/")?;
            let (dir_name, file) = rest.split_once('/')?;
            if file != "SKILL.md" {
                return None;
            }
            let Entry::File { bytes, .. } = entry else {
                return None;
            };
            let text = String::from_utf8_lossy(bytes);
            Some(
                text.lines()
                    .find_map(|l| l.strip_prefix("name: "))
                    .unwrap_or_else(|| panic!("{dir_name}/SKILL.md has no `name:`"))
                    .to_string(),
            )
        })
        .collect();
    found.sort();
    found.dedup();
    assert_eq!(found, EXPECTED, "the installed skill set, by name, changed");
    let mut dirs: Vec<&str> = tree
        .keys()
        .filter_map(|path| path.strip_prefix("claude/skills/"))
        .filter_map(|rest| rest.split_once('/').map(|(dir, _)| dir))
        .collect();
    dirs.sort();
    dirs.dedup();
    assert_eq!(
        dirs,
        ["config", "flow", "review", "spec", "task", "vibe"],
        "the installed directories changed"
    );

    for retired in ["using-spec", "spec-strategy", "spec-feature"] {
        assert!(
            !tree.contains_key(&format!("claude/skills/{retired}/SKILL.md")),
            "retired skill `{retired}` is still installed"
        );
    }
    // The root owns routing, and it is the one the installer requires first.
    let root = tree
        .get("claude/skills/vibe/SKILL.md")
        .expect("the root vibe skill ships");
    let Entry::File { bytes, .. } = root else {
        panic!("vibe/SKILL.md is not a regular file");
    };
    let text = String::from_utf8_lossy(bytes);
    for capability in ["`spec`", "`flow`", "`review`", "`task`"] {
        assert!(
            text.contains(capability),
            "the root skill does not route to {capability}"
        );
    }
}

#[test]
fn no_tests_or_source_only_artifacts_are_embedded() {
    let embedded = embedded_paths();
    assert!(
        embedded.len() > 30,
        "the embedded set looks empty: {}",
        embedded.len()
    );
    const SOURCE_ONLY: [&str; 6] = [
        "tests",
        "engine",
        "bin",
        "hooks-fallback",
        "hooks",
        "node_modules",
    ];
    for path in &embedded {
        for component in path.split('/') {
            assert!(
                !SOURCE_ONLY.contains(&component) || path.starts_with("payload/"),
                "{path}: `{component}` is source-only and must not ship"
            );
        }
        let name = path.rsplit('/').next().unwrap();
        assert!(
            !(name.contains(".test.") || name.ends_with(".mjs")),
            "{path}: a test artifact"
        );
        // A skill's own contributor guide stays in the repo. (`vibe`'s managed-block
        // template, reference/templates/AGENTS.md, is data, not a guide.)
        assert!(
            !(name == "AGENTS.md" && path.matches('/').count() == 2),
            "{path}: a contributor guide"
        );
    }
    // Control: the filter is not vacuous.
    for must in [
        "skills/vibe/SKILL.md",
        "skills/flow/state-machine.json",
        "skills/flow/content/policy.json",
        "skills/spec/reference/layered.md",
        "skills/spec/scripts/validate.sh",
        "skills/review/SKILL.md",
        "skills/task/SKILL.md",
    ] {
        assert!(
            embedded.contains(&must),
            "{must} missing from the embedded set"
        );
    }

    // The same holds for what lands on disk.
    let (_home, dir) = materialized("payload-no-tests");
    for rel in snapshot(&dir).keys() {
        assert!(
            !rel.split('/')
                .any(|c| c == "tests" || c == "engine" || c == "hooks-fallback"),
            "{rel} was materialized"
        );
    }
}

#[test]
fn shims_render_their_binary_host_and_document_the_contract() {
    for (host, marker) in [
        ("opencode", "// vibe:opencode-shim v1"),
        ("omp", "// vibe:omp-shim v1"),
    ] {
        let text =
            vibe::payload::shim_text(host, Path::new("/opt/vibe/bin/vibe"), "1.2.3").unwrap();
        assert_eq!(text.lines().next(), Some(marker), "{host}");
        assert!(!text.contains("{{"), "{host}");
        assert!(
            text.contains("const VIBE = \"/opt/vibe/bin/vibe\";"),
            "{host}"
        );
        assert!(
            text.contains(&format!("const HOST = \"{host}\";")),
            "{host}"
        );
        assert!(text.contains("VERSION = \"1.2.3\""), "{host}");
        // The header documents the JSON contract both ways.
        for needle in [
            "hook <session-start|prompt|pre-tool|post-tool|stop> --host",
            "exit 2",
            "fails open",
        ] {
            assert!(text.contains(needle), "{host}: header lacks `{needle}`");
        }
    }
    // A binary path the payload cannot quote safely is refused.
    assert!(vibe::payload::shim_text("omp", Path::new("/a\"b/vibe"), "1.2.3").is_err());
}

#[test]
fn omp_catalog_names_the_marketplace_and_the_extension_package() {
    let (_home, dir) = materialized("payload-omp");
    let catalog = json(&dir.join(".omp-plugin/marketplace.json"));
    assert_eq!(catalog["name"], "vibe");
    assert_eq!(catalog["plugins"][0]["name"], "vibe");
    assert_eq!(catalog["plugins"][0]["source"], "./omp");
    assert_eq!(catalog["plugins"][0]["version"], env!("CARGO_PKG_VERSION"));
    let package = json(&dir.join("omp/package.json"));
    assert_eq!(package["omp"]["extensions"][0], "./vibe.ts");
    assert_eq!(package["version"], env!("CARGO_PKG_VERSION"));
}

#[test]
fn tooling_skill_reliability_5_refresh_keeps_legacy_runtime() {
    let home = Home::new("payload-legacy-runtime");
    let p = paths(&home);
    let dir = materialize(&p, Path::new(BIN), VERSION).unwrap();
    let legacy = dir.join("claude/skills/vibe");
    fs::write(legacy.join("state.json"), b"live").unwrap();
    fs::create_dir_all(legacy.join("evidence")).unwrap();
    fs::write(legacy.join("evidence/quick.md"), b"receipt").unwrap();
    materialize(&p, Path::new(BIN), VERSION).unwrap();
    assert_eq!(fs::read(legacy.join("state.json")).unwrap(), b"live");
    assert_eq!(
        fs::read(legacy.join("evidence/quick.md")).unwrap(),
        b"receipt"
    );
}

#[test]
fn tooling_skill_reliability_6_keeps_foreign_same_name() {
    let home = Home::new("omp-hub-dedup");
    let p = paths(&home);
    let state = vibe::state::State::default();
    home.write(
        ".agents/skills/vibe/SKILL.md",
        "---\nname: vibe\n---\nforeign",
    );
    home.write(".agents/skills/custom/SKILL.md", "---\nname: custom\n---\n");
    let dir =
        vibe::payload::materialize_with_hub(&p, Path::new(BIN), VERSION, Some(&state)).unwrap();
    assert!(dir.join("omp/skills/vibe/SKILL.md").is_file());
    assert!(home.path(".agents/skills/custom/SKILL.md").is_file());
}

#[cfg(unix)]
#[test]
fn tooling_skill_reliability_6_deduplicates_an_owned_identical_link() {
    let home = Home::new("omp-owned-hub");
    let p = paths(&home);
    let dir = materialize(&p, Path::new(BIN), VERSION).unwrap();
    let source = home.path("toolkit/vibe");
    fs::create_dir_all(&source).unwrap();
    fs::copy(
        dir.join("omp/skills/vibe/SKILL.md"),
        source.join("SKILL.md"),
    )
    .unwrap();
    let hub = home.path(".agents/skills/vibe");
    fs::create_dir_all(hub.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&source, &hub).unwrap();
    let mut state = vibe::state::State::default();
    state
        .owned
        .links
        .push((hub.display().to_string(), source.display().to_string()));
    vibe::payload::materialize_with_hub(&p, Path::new(BIN), VERSION, Some(&state)).unwrap();
    assert!(!dir.join("omp/skills/vibe/SKILL.md").exists());
    assert!(hub.join("SKILL.md").is_file());
    vibe::payload::materialize_with_hub(&p, Path::new(BIN), VERSION, Some(&state)).unwrap();
    assert!(!dir.join("omp/skills/vibe/SKILL.md").exists());
}

#[cfg(unix)]
#[test]
fn tooling_skill_reliability_6_full_dedup_preserves_legacy_runtime() {
    fn copy_tree(src: &Path, dst: &Path) {
        fs::create_dir_all(dst).unwrap();
        for entry in fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            let to = dst.join(entry.file_name());
            if entry.path().is_dir() {
                copy_tree(&entry.path(), &to);
            } else {
                fs::copy(entry.path(), to).unwrap();
            }
        }
    }
    let home = Home::new("omp-all-hub-runtime");
    let p = paths(&home);
    let dir = materialize(&p, Path::new(BIN), VERSION).unwrap();
    let mut state = vibe::state::State::default();
    for name in ["vibe", "flow", "spec", "review", "task", "config"] {
        let source = home.path(&format!("toolkit/{name}"));
        copy_tree(&dir.join("omp/skills").join(name), &source);
        let hub = home.path(&format!(".agents/skills/{name}"));
        fs::create_dir_all(hub.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&source, &hub).unwrap();
        state
            .owned
            .links
            .push((hub.display().to_string(), source.display().to_string()));
    }
    let legacy = dir.join("omp/skills/vibe");
    fs::write(legacy.join("state.json"), b"live").unwrap();
    fs::create_dir_all(legacy.join("evidence")).unwrap();
    fs::write(legacy.join("evidence/quick.md"), b"receipt").unwrap();
    for _ in 0..2 {
        vibe::payload::materialize_with_hub(&p, Path::new(BIN), VERSION, Some(&state)).unwrap();
        assert_eq!(fs::read(legacy.join("state.json")).unwrap(), b"live");
        assert_eq!(
            fs::read(legacy.join("evidence/quick.md")).unwrap(),
            b"receipt"
        );
        assert!(!legacy.join("SKILL.md").exists());
    }
}

#[test]
fn tooling_skill_reliability_7_all_packaged_skill_links_resolve() {
    let (_home, dir) = materialized("skill-links");
    let skills = dir.join("claude/skills");
    let entries: Vec<_> = fs::read_dir(&skills)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(entries.len(), 6);
    for skill in entries {
        let text = fs::read_to_string(skill.join("SKILL.md")).unwrap();
        let name = skill.file_name().unwrap().to_str().unwrap();
        assert!(text.lines().any(|line| line == format!("name: {name}")));
        for part in text.split("](").skip(1) {
            let Some((link, _)) = part.split_once(')') else {
                continue;
            };
            let path = link.split('#').next().unwrap();
            if path.is_empty() || path.contains("://") {
                continue;
            }
            assert!(
                skill.join(path).exists(),
                "{name}: bundled link {link} is missing"
            );
        }
    }
}
