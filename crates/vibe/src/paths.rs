//! Every path the program touches derives from [`Paths`].
use std::fs;
use std::path::{Component, Path, PathBuf};
use vibe_core::dirs::{Env, Kind};

/// An agent harness vibe projects into.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Harness {
    /// Claude Code.
    Claude,
    /// Codex CLI.
    Codex,
    /// OpenCode.
    Opencode,
    /// Factory Droid.
    Droid,
    /// Hermes Agent.
    Hermes,
    /// OMP (oh-my-pi).
    Omp,
}

impl Harness {
    /// Every harness, in canonical order.
    pub const ALL: [Harness; 6] = [
        Harness::Claude,
        Harness::Codex,
        Harness::Opencode,
        Harness::Droid,
        Harness::Hermes,
        Harness::Omp,
    ];

    /// The harness id used in files and on the command line.
    pub fn id(self) -> &'static str {
        match self {
            Harness::Claude => "claude",
            Harness::Codex => "codex",
            Harness::Opencode => "opencode",
            Harness::Droid => "droid",
            Harness::Hermes => "hermes",
            Harness::Omp => "omp",
        }
    }

    /// Parses a harness id; `None` for anything else.
    pub fn parse(s: &str) -> Option<Harness> {
        Harness::ALL.into_iter().find(|h| h.id() == s)
    }
}

/// Where `vibe install` puts its project-level wiring.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// The user's own configuration, active in every repository.
    #[default]
    Global,
    /// One repository, given by its root.
    Local(PathBuf),
}

/// The resolved location of the store, the state and each harness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// The user's home directory.
    pub home: PathBuf,
    /// The store root.
    pub store: PathBuf,
    /// The state directory.
    pub state_dir: PathBuf,
    /// The data directory: `VIBE_DATA`, else `$XDG_DATA_HOME/vibe`, else `~/.local/share/vibe`.
    pub data_dir: PathBuf,
    /// The Claude config directory.
    pub claude_dir: PathBuf,
    /// The value of `CLAUDE_CONFIG_DIR` when the environment set it; `None` when it was unset.
    pub claude_config_env: Option<PathBuf>,
    /// The Claude user-level JSON file holding MCP servers.
    pub claude_json: PathBuf,
    /// The Codex home directory.
    pub codex_dir: PathBuf,
    /// The Factory config directory.
    pub factory_dir: PathBuf,
    /// The OpenCode config directory.
    pub opencode_dir: PathBuf,
    /// The Hermes home directory: `HERMES_HOME` or `~/.hermes`.
    pub hermes_dir: PathBuf,
    /// The OMP agent directory.
    pub omp_dir: PathBuf,
    /// The shared skills hub.
    pub agents_skills: PathBuf,
    /// Extra roots a run may write under: the repository of a `--local` run and the directory
    /// beside the binary where the multicall links go. Empty for a plain run.
    pub extra_roots: Vec<PathBuf>,
}

impl Paths {
    /// Resolves every path from `env`; fails only when no home directory is known.
    pub fn from_env(env: &Env) -> vibe_core::Result<Paths> {
        let home = env.home()?;
        let store = env.app_dir("VIBE_STORE", Kind::Config, "vibe")?;
        let state_dir = env.app_dir("VIBE_STATE", Kind::State, "vibe")?;
        let data_dir = match env.var("VIBE_DATA") {
            Some(dir) => PathBuf::from(dir),
            None => env
                .var("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(".local").join("share"))
                .join("vibe"),
        };
        let claude_override = env.var("CLAUDE_CONFIG_DIR").map(PathBuf::from);
        let claude_json = match &claude_override {
            Some(dir) => dir.join(".claude.json"),
            None => home.join(".claude.json"),
        };
        let claude_dir = claude_override
            .clone()
            .unwrap_or_else(|| home.join(".claude"));
        let codex_dir = env
            .var("CODEX_HOME")
            .map_or_else(|| home.join(".codex"), PathBuf::from);
        // Third-party harness directories follow each tool's own convention, not vibe's roots.
        // OpenCode resolves its config dir as `XDG_CONFIG_HOME` or `~/.config`, then `/opencode`,
        // on every platform (its bundle: `XDG_CONFIG_HOME || join(homedir, ".config")`), so it
        // never reads `%APPDATA%` — unlike `dirs::Env`, which owns vibe's own store and state and
        // does take `%APPDATA%`/`%LOCALAPPDATA%` on Windows. An XDG path that is not absolute on
        // the host is ignored: joining it would produce a relative directory.
        let xdg = env
            .var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config"));
        let hermes_dir = env
            .var("HERMES_HOME")
            .map_or_else(|| home.join(".hermes"), PathBuf::from);
        Ok(Paths {
            hermes_dir,
            omp_dir: home.join(".omp").join("agent"),
            factory_dir: home.join(".factory"),
            opencode_dir: xdg.join("opencode"),
            agents_skills: home.join(".agents").join("skills"),
            home,
            store,
            state_dir,
            data_dir,
            claude_dir,
            claude_config_env: claude_override,
            claude_json,
            codex_dir,
            extra_roots: Vec::new(),
        })
    }

    /// A copy that may also write under `root` (a repository, or the directory of the binary).
    pub fn with_root(&self, root: &Path) -> Paths {
        let mut paths = self.clone();
        if !paths.extra_roots.iter().any(|r| r == root) {
            paths.extra_roots.push(root.to_path_buf());
        }
        paths
    }

    /// Refuses projection through an ancestor that escapes the configured target root.
    /// The root itself may be intentionally linked; store source links are not inspected.
    pub fn guard_parent(&self, path: &Path) -> Result<(), String> {
        let fail = |why: &str| format!("{}: {why}", path.display());
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(fail("parent traversal in projection target"));
        }
        let roots = [
            &self.claude_dir,
            &self.codex_dir,
            &self.factory_dir,
            &self.opencode_dir,
            &self.hermes_dir,
            &self.omp_dir,
            &self.agents_skills,
            &self.state_dir,
            &self.store,
            &self.home,
        ];
        let root = roots
            .into_iter()
            .chain(self.extra_roots.iter())
            .filter(|r| path.starts_with(r))
            .max_by_key(|r| r.components().count())
            .ok_or_else(|| fail("outside configured projection roots"))?;
        let physical_root = physical(root).map_err(|e| fail(&e.to_string()))?;
        let target = if path == root {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        let physical_parent = physical(target).map_err(|e| fail(&e.to_string()))?;
        if !physical_parent.starts_with(&physical_root) {
            return Err(fail("physical projection path escapes configured root"));
        }
        Ok(())
    }

    /// The store configuration file.
    pub fn store_json(&self) -> PathBuf {
        self.store.join("store.json")
    }

    /// The store's root instructions.
    pub fn store_agents(&self) -> PathBuf {
        self.store.join("AGENTS.md")
    }

    /// The store's canonical MCP list.
    pub fn store_mcp(&self) -> PathBuf {
        self.store.join("mcp.json")
    }

    /// The store's shared skills directory.
    pub fn store_skills(&self) -> PathBuf {
        self.store.join("skills")
    }

    /// The projection state file.
    pub fn state_file(&self) -> PathBuf {
        self.state_dir.join("state.json")
    }

    /// The directory that holds one materialized plugin marketplace per version.
    pub fn plugins_dir(&self) -> PathBuf {
        self.data_dir.join("plugins")
    }

    /// The projection lock file.
    pub fn lock_file(&self) -> PathBuf {
        self.state_dir.join("lock")
    }
}

/// Resolve a path that may not exist, without treating a dangling link as a missing directory.
fn physical(path: &Path) -> std::io::Result<PathBuf> {
    let mut ancestor = path;
    loop {
        match fs::symlink_metadata(ancestor) {
            Ok(_) => {
                let mut resolved = fs::canonicalize(ancestor)?;
                if let Ok(suffix) = path.strip_prefix(ancestor) {
                    resolved.push(suffix);
                }
                return Ok(resolved);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                ancestor = ancestor.parent().ok_or(e)?;
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    fn env(vars: &[(&str, &str)]) -> Env {
        Env::new(
            vars.iter().map(|(k, v)| (k.to_string(), v.to_string())),
            false,
        )
    }

    /// An absolute path as the *host* spells one: `Path::is_absolute` follows the running
    /// platform even though this `Env` describes a unix one, so `/x` is relative on Windows.
    fn abs(component: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:\\{component}"))
        } else {
            PathBuf::from(format!("/{component}"))
        }
    }

    #[test]
    fn paths_default_layout() {
        let p = Paths::from_env(&env(&[("HOME", "/h")])).unwrap();
        assert_eq!(p.home, PathBuf::from("/h"));
        assert_eq!(p.store, PathBuf::from("/h/.config/vibe"));
        assert_eq!(p.state_dir, PathBuf::from("/h/.local/state/vibe"));
        assert_eq!(p.data_dir, PathBuf::from("/h/.local/share/vibe"));
        assert_eq!(
            p.plugins_dir(),
            PathBuf::from("/h/.local/share/vibe/plugins")
        );
        assert_eq!(p.claude_dir, PathBuf::from("/h/.claude"));
        assert_eq!(p.claude_config_env, None);
        assert_eq!(p.claude_json, PathBuf::from("/h/.claude.json"));
        assert_eq!(p.codex_dir, PathBuf::from("/h/.codex"));
        assert_eq!(p.factory_dir, PathBuf::from("/h/.factory"));
        assert_eq!(p.opencode_dir, PathBuf::from("/h/.config/opencode"));
        assert_eq!(p.hermes_dir, PathBuf::from("/h/.hermes"));
        assert_eq!(p.omp_dir, PathBuf::from("/h/.omp/agent"));
        assert_eq!(p.agents_skills, PathBuf::from("/h/.agents/skills"));
        assert_eq!(p.store_json(), PathBuf::from("/h/.config/vibe/store.json"));
        assert_eq!(p.store_agents(), PathBuf::from("/h/.config/vibe/AGENTS.md"));
        assert_eq!(p.store_mcp(), PathBuf::from("/h/.config/vibe/mcp.json"));
        assert_eq!(p.store_skills(), PathBuf::from("/h/.config/vibe/skills"));
        assert_eq!(
            p.state_file(),
            PathBuf::from("/h/.local/state/vibe/state.json")
        );
        assert_eq!(p.lock_file(), PathBuf::from("/h/.local/state/vibe/lock"));
    }

    #[test]
    fn paths_honour_overrides() {
        let xdg = abs("x");
        let p = Paths::from_env(&env(&[
            ("HOME", "/h"),
            ("VIBE_STORE", "/s"),
            ("VIBE_STATE", "/t"),
            ("VIBE_DATA", "/d"),
            ("CODEX_HOME", "/cx"),
            ("HERMES_HOME", "/hm"),
            ("CLAUDE_CONFIG_DIR", "/c"),
            ("XDG_CONFIG_HOME", &xdg.to_string_lossy()),
        ]))
        .unwrap();
        assert_eq!(p.store, PathBuf::from("/s"));
        assert_eq!(p.state_dir, PathBuf::from("/t"));
        assert_eq!(p.data_dir, PathBuf::from("/d"));
        assert_eq!(p.codex_dir, PathBuf::from("/cx"));
        assert_eq!(p.hermes_dir, PathBuf::from("/hm"));
        assert_eq!(p.claude_dir, PathBuf::from("/c"));
        assert_eq!(p.claude_config_env, Some(PathBuf::from("/c")));
        assert_eq!(p.claude_json, PathBuf::from("/c/.claude.json"));
        assert_eq!(p.opencode_dir, xdg.join("opencode"));
    }

    /// The two roots differ on Windows for a reason: vibe's own store moves to `%APPDATA%`, but
    /// the OpenCode plugin has to land where OpenCode itself looks (`~/.config/opencode`, on
    /// every platform). Both rules are pinned here so neither drifts into the other.
    #[test]
    fn windows_store_uses_appdata_but_opencode_stays_dot_config() {
        let env = Env::new(
            [
                ("USERPROFILE", "C:\\U"),
                ("APPDATA", "C:\\U\\AppData\\Roaming"),
                ("LOCALAPPDATA", "C:\\U\\AppData\\Local"),
            ]
            .map(|(k, v)| (k.to_string(), v.to_string())),
            true,
        );
        let p = Paths::from_env(&env).unwrap();
        assert_eq!(
            p.store,
            PathBuf::from("C:\\U\\AppData\\Roaming").join("vibe")
        );
        assert_eq!(
            p.opencode_dir,
            PathBuf::from("C:\\U").join(".config").join("opencode")
        );
    }

    #[test]
    fn claude_config_dir_equal_to_default_dir_still_moves_the_json() {
        let p =
            Paths::from_env(&env(&[("HOME", "/h"), ("CLAUDE_CONFIG_DIR", "/h/.claude")])).unwrap();
        assert_eq!(p.claude_dir, PathBuf::from("/h/.claude"));
        assert_eq!(p.claude_config_env, Some(PathBuf::from("/h/.claude")));
        assert_eq!(p.claude_json, PathBuf::from("/h/.claude/.claude.json"));
    }

    #[test]
    fn paths_on_windows_use_appdata_and_localappdata() {
        let env = Env::new(
            [
                ("USERPROFILE", "C:\\U"),
                ("APPDATA", "C:\\U\\AppData\\Roaming"),
                ("LOCALAPPDATA", "C:\\U\\AppData\\Local"),
            ]
            .map(|(k, v)| (k.to_string(), v.to_string())),
            true,
        );
        let p = Paths::from_env(&env).unwrap();
        assert_eq!(p.home, PathBuf::from("C:\\U"));
        assert_eq!(
            p.store,
            PathBuf::from("C:\\U\\AppData\\Roaming").join("vibe")
        );
        assert_eq!(
            p.state_dir,
            PathBuf::from("C:\\U\\AppData\\Local").join("vibe")
        );
    }

    #[test]
    fn data_dir_follows_xdg_data_home_when_absolute() {
        let xdg = abs("xdg");
        let p = Paths::from_env(&env(&[
            ("HOME", "/h"),
            ("XDG_DATA_HOME", &xdg.to_string_lossy()),
        ]))
        .unwrap();
        assert_eq!(p.data_dir, xdg.join("vibe"));
        let p = Paths::from_env(&env(&[("HOME", "/h"), ("XDG_DATA_HOME", "rel")])).unwrap();
        assert_eq!(p.data_dir, PathBuf::from("/h/.local/share/vibe"));
    }

    #[test]
    fn paths_need_a_home() {
        assert!(Paths::from_env(&env(&[])).is_err());
    }

    #[test]
    fn harness_parse_roundtrip() {
        for h in Harness::ALL {
            assert_eq!(Harness::parse(h.id()), Some(h));
        }
        assert_eq!(Harness::parse("nope"), None);
        assert_eq!(Harness::parse("Claude"), None);
        let ids: Vec<&str> = Harness::ALL.iter().map(|h| h.id()).collect();
        assert_eq!(
            ids,
            ["claude", "codex", "opencode", "droid", "hermes", "omp"]
        );
    }
}
