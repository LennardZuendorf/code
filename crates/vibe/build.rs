//! Generates the table of files the `vibe` binary embeds (`$OUT_DIR/embedded.rs`).
//!
//! Two sources feed it. The plugin payload templates live in `crates/vibe/payload/`. The skills
//! (`vibe`, `spec`, `flow`, `review`, `task`, `config`) are embedded from their repository sources,
//! `vibe/`, `spec/`, `flow/`, `review/`, `tasks/` and `config/`, because no checkout exists where the
//! binary runs. Each skill has an explicit allowlist of what it needs at runtime, so a new
//! source-only file never ships by accident.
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

/// What one skill embeds: the name Claude shows, the directory it installs to, its source
/// directory and the allowlist.
struct Skill {
    /// The frontmatter `name:`. Claude reads the namespace from here, never from the path.
    name: &'static str,
    /// The directory under `skills/`, hence also under `.agents/skills/` once installed.
    /// It is *not* always the name: the flow skill keeps the legacy `vibe` path because the
    /// frozen parity corpus and the engine read it, so the root `vibe` skill sits beside it.
    dir: &'static str,
    source: &'static str,
    /// Regular files, relative to `source`, and directories (a trailing `/`) copied whole.
    allow: &'static [&'static str],
}

/// `vibe`: the root. It only carries `SKILL.md`; it owns routing and points at the other four.
/// `spec`: the spec layer, its guides and references, its agents, and the three scripts
/// `SKILL.md` still names for a flat legacy root. `hooks/`, `tests/`, `AGENTS.md` and the other
/// scripts are not referenced at runtime.
/// `flow`: the state machine and the content and reference data the flow reads. The Node
/// `engine/`, `bin/`, `hooks/`, `hooks-fallback/`, `scripts/` and `tests/` are source-only:
/// `SKILL.md` calls `vibe flow …`, which the binary serves.
/// `review`: the skill is also the engine's single source: `brief.rs` embeds it and reads
/// its fenced sections when building a brief, and the README explains the capability to a human.
/// `task`: the agent-facing half of `vibe task`; the README is the human half.
/// `config`: the store model — what `~/.config/vibe` holds, how install and sync project it, and
/// why a host's own file is never the place to edit. The CLI reference stays in `docs/cli.md`.
const SKILLS: &[Skill] = &[
    Skill {
        name: "vibe",
        dir: "vibe",
        source: "vibe",
        allow: &["SKILL.md"],
    },
    Skill {
        name: "spec",
        dir: "spec",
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
        name: "flow",
        dir: "flow",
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
        dir: "review",
        source: "review",
        allow: &["SKILL.md", "README.md"],
    },
    Skill {
        name: "task",
        dir: "task",
        source: "tasks",
        allow: &["SKILL.md", "README.md"],
    },
    Skill {
        name: "config",
        dir: "config",
        source: "config",
        allow: &["SKILL.md"],
    },
];

mod build_path;

type Found = Vec<(String, PathBuf, bool)>;

fn main() -> Result<(), Box<dyn Error>> {
    let out = PathBuf::from(env::var("OUT_DIR")?);
    let profile_dir = build_path::profile_dir(&out);
    println!(
        "cargo:rustc-env=VIBE_BUILD_PROFILE_DIR={}",
        profile_dir
            .as_deref()
            .map_or_else(String::new, |path| path.display().to_string())
    );
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let repo = manifest.join("../..").canonicalize()?;
    println!("cargo:rerun-if-changed={}", repo.join(".git").display());
    let git = |args: &[&str]| -> Option<String> {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(&repo)
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8(output.stdout).ok()?;
        Some(text.trim().to_owned())
    };
    let owns_checkout = git(&["rev-parse", "--show-toplevel"])
        .and_then(|path| PathBuf::from(path).canonicalize().ok())
        .is_some_and(|root| root == repo);
    let revision = if owns_checkout {
        let mut refs = vec!["HEAD".to_string()];
        if let Some(head) = git(&["symbolic-ref", "-q", "HEAD"]) {
            refs.push(head);
        }
        for reference in refs {
            if let Some(path) = git(&["rev-parse", "--git-path", &reference]) {
                println!("cargo:rerun-if-changed={}", repo.join(path).display());
            }
        }
        git(&["rev-parse", "--short=12", "HEAD"]).filter(|s| !s.is_empty())
    } else {
        None
    }
    .unwrap_or_else(|| "unknown".to_string());
    println!("cargo:rustc-env=VIBE_SOURCE_REVISION={revision}");
    let mut found: Found = Vec::new();

    let payload = manifest.join("payload");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", payload.display());
    walk(&payload, &payload, "payload", &mut found)?;

    for skill in SKILLS {
        let root = repo.join(skill.source);
        println!("cargo:rerun-if-changed={}", root.display());
        // The installed path and the name in it must agree, or an agent reading
        // `.agents/skills/<dir>/SKILL.md` gets a skill the host labels differently.
        let text = fs::read_to_string(root.join("SKILL.md"))
            .map_err(|e| format!("{}: {e}", root.join("SKILL.md").display()))?;
        let want = format!("\nname: {}\n", skill.name);
        if !text.starts_with(&format!("name: {}\n", skill.name)) && !text.contains(&want) {
            return Err(format!(
                "{}: SKILL.md does not declare `name: {}`",
                root.display(),
                skill.name
            )
            .into());
        }
        let prefix = format!("skills/{}", skill.dir);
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
