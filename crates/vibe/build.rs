//! Generates the table of files the `vibe` binary embeds (`$OUT_DIR/embedded.rs`).
//!
//! Two sources feed it. The plugin payload templates live in `crates/vibe/payload/`. The skills
//! (`spec`, `using-spec`, `vibe`, `review`) are embedded from their repository sources, `spec/`,
//! `flow/` and `review/`, because no checkout exists where the binary runs. Each skill has an
//! explicit allowlist of what it needs at runtime, so a new source-only file never ships by
//! accident.
//! Whatever the allowlist names, a `tests` directory at any depth and every dotfile are skipped
//! (`.claude-plugin/` is a directory, so the payload manifest inside it ships).
//!
//! This is a build script, not the `include_dir` crate, because the workspace's dependency
//! graph is pinned to `clap`, `serde` and `serde_json` (`vibe-parity`'s `ALLOWED_EXTERNAL`).
use std::env;
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

/// What one skill embeds: a name in the plugin, its source directory and the allowlist.
struct Skill {
    name: &'static str,
    source: &'static str,
    /// Regular files, relative to `source`, and directories (a trailing `/`) copied whole.
    allow: &'static [&'static str],
}

/// `spec`: the router, its guides and references, its agents, and the three scripts
/// `SKILL.md` still names for a flat legacy root. `hooks/`, `tests/`, `AGENTS.md`,
/// `using-spec/` (a sibling skill) and the other scripts are not referenced at runtime.
/// `vibe`: the router, the state machine and the content and reference data the flow reads.
/// The Node `engine/`, `bin/`, `hooks/`, `hooks-fallback/`, `scripts/` and `tests/` are
/// source-only: `SKILL.md` calls `vibe flow …`, which the binary serves.
/// `review`: the skill is also the engine's single source: `brief.rs` embeds it and reads
/// its fenced sections when building a brief, and the README explains the capability to a human.
const SKILLS: &[Skill] = &[
    Skill {
        name: "spec",
        source: "spec",
        allow: &[
            "SKILL.md",
            "README.md",
            "feature.md",
            "strategy.md",
            "reference/",
            "agents/",
            "scripts/validate.sh",
            "scripts/check-drift.sh",
            "scripts/list-specs.sh",
        ],
    },
    Skill {
        name: "using-spec",
        source: "spec/using-spec",
        allow: &["SKILL.md"],
    },
    Skill {
        name: "vibe",
        source: "flow",
        allow: &[
            "SKILL.md",
            "state-machine.json",
            "state.example.json",
            "gsd.md",
            "content/",
            "reference/deps.json",
            "reference/gsd-aliases.json",
            "reference/templates/AGENTS.md",
        ],
    },
    Skill {
        name: "review",
        source: "review",
        allow: &["SKILL.md", "README.md"],
    },
];

type Found = Vec<(String, PathBuf, bool)>;

fn main() -> Result<(), Box<dyn Error>> {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let repo = manifest.join("../..").canonicalize()?;
    let mut found: Found = Vec::new();

    let payload = manifest.join("payload");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", payload.display());
    walk(&payload, &payload, "payload", &mut found)?;

    for skill in SKILLS {
        let root = repo.join(skill.source);
        println!("cargo:rerun-if-changed={}", root.display());
        let prefix = format!("skills/{}", skill.name);
        for entry in skill.allow {
            match entry.strip_suffix('/') {
                Some(dir) => walk(&root.join(dir), &root, &prefix, &mut found)?,
                None => {
                    let path = root.join(entry);
                    let meta = fs::symlink_metadata(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    if !meta.is_file() {
                        return Err(format!("{}: not a regular file", path.display()).into());
                    }
                    found.push((format!("{prefix}/{entry}"), path, executable(&meta)));
                }
            }
        }
    }

    found.sort();
    found.dedup();
    let mut code = String::from("pub static EMBEDDED: &[(&str, &[u8], bool)] = &[\n");
    for (rel, path, exec) in &found {
        writeln!(
            code,
            "    ({rel:?}, include_bytes!({:?}), {exec}),",
            path.display().to_string()
        )?;
    }
    code.push_str("];\n");
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("embedded.rs"),
        code,
    )?;
    Ok(())
}

/// Collects every regular file under `dir`, named `<prefix>/<path relative to base>`.
/// A symlink is an error: Codex and Droid drop linked files, so none may ship.
fn walk(dir: &Path, base: &Path, prefix: &str, out: &mut Found) -> Result<(), Box<dyn Error>> {
    let mut entries = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        let rel = path
            .strip_prefix(base)?
            .to_string_lossy()
            .replace('\\', "/");
        if meta.file_type().is_symlink() {
            return Err(format!("{}: symlinks cannot ship in a plugin", path.display()).into());
        }
        if meta.is_dir() {
            if name == "tests" {
                continue;
            }
            walk(&path, base, prefix, out)?;
        } else if meta.is_file() {
            if name.starts_with('.') {
                continue;
            }
            out.push((format!("{prefix}/{rel}"), path, executable(&meta)));
        }
    }
    Ok(())
}

fn executable(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}
