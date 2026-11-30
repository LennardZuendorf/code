//! Where a task workspace lives and what it contains (design §5.1).
use std::path::{Path, PathBuf};

use vibe_core::dirs::Env;

use super::id;

/// The folder that holds every workspace.
pub fn workspaces_root(env: &Env) -> Result<PathBuf, String> {
    match env.var("VIBE_WORKSPACES") {
        Some(over) => {
            let path = PathBuf::from(over);
            if path.is_absolute() {
                Ok(path)
            } else {
                Err(format!(
                    "VIBE_WORKSPACES must be an absolute path, got {over:?}"
                ))
            }
        }
        None => env
            .home()
            .map(|home| home.join("vibe-tasks"))
            .map_err(|e| e.to_string()),
    }
}

/// The root folder of workspace `id`; the id is validated first.
pub fn workspace_root(env: &Env, id: &str) -> Result<PathBuf, String> {
    id::validate(id)?;
    Ok(workspaces_root(env)?.join(id))
}

/// The paths inside one workspace root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The workspace root (the flow root).
    pub root: PathBuf,
}

impl Layout {
    /// The task's feature spec folder, outside every repository.
    pub fn spec_dir(&self) -> PathBuf {
        self.root.join("spec")
    }

    /// The brief the task was started from.
    pub fn brief(&self) -> PathBuf {
        self.root.join("brief.md")
    }

    /// The workspace's `.vibe` folder.
    pub fn vibe_dir(&self) -> PathBuf {
        self.root.join(".vibe")
    }

    /// The generated instructions file.
    pub fn agents_md(&self) -> PathBuf {
        self.root.join("AGENTS.md")
    }

    /// The `CLAUDE.md` link to the instructions file.
    pub fn claude_md(&self) -> PathBuf {
        self.root.join("CLAUDE.md")
    }

    /// The link to the primary repository's flow data.
    pub fn flow_link(&self) -> PathBuf {
        self.root.join(".agents").join("flow")
    }

    /// The worktree folder of repository `name`.
    pub fn repo_dir(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// The workspace root as a path.
    pub fn path(&self) -> &Path {
        &self.root
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    fn env(vars: &[(&str, &str)]) -> Env {
        Env::new(
            vars.iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string())),
            false,
        )
    }

    #[test]
    fn workspaces_root_defaults_to_home_vibe_tasks() {
        let e = env(&[("HOME", "/home/u")]);
        assert_eq!(
            workspaces_root(&e).unwrap(),
            PathBuf::from("/home/u/vibe-tasks")
        );
    }

    #[test]
    fn workspaces_root_honours_override() {
        let e = env(&[("HOME", "/home/u"), ("VIBE_WORKSPACES", "/data/ws")]);
        assert_eq!(workspaces_root(&e).unwrap(), PathBuf::from("/data/ws"));
    }

    #[test]
    fn workspaces_root_empty_override_is_unset() {
        let e = env(&[("HOME", "/home/u"), ("VIBE_WORKSPACES", "")]);
        assert_eq!(
            workspaces_root(&e).unwrap(),
            PathBuf::from("/home/u/vibe-tasks")
        );
    }

    #[test]
    fn workspaces_root_rejects_relative_override() {
        let e = env(&[("HOME", "/home/u"), ("VIBE_WORKSPACES", "rel/ws")]);
        let err = workspaces_root(&e).unwrap_err();
        assert!(err.contains("VIBE_WORKSPACES"), "{err}");
    }

    #[test]
    fn workspaces_root_needs_home_without_override() {
        assert!(workspaces_root(&env(&[])).is_err());
    }

    #[test]
    fn workspace_root_joins_id_and_validates() {
        let e = env(&[("HOME", "/home/u")]);
        assert_eq!(
            workspace_root(&e, "login-fix").unwrap(),
            PathBuf::from("/home/u/vibe-tasks/login-fix")
        );
        assert!(workspace_root(&e, "..").is_err());
        assert!(workspace_root(&e, "a/b").is_err());
    }

    #[test]
    fn layout_paths_hang_off_the_root() {
        let l = Layout {
            root: PathBuf::from("/w/t"),
        };
        assert_eq!(l.spec_dir(), PathBuf::from("/w/t/spec"));
        assert_eq!(l.brief(), PathBuf::from("/w/t/brief.md"));
        assert_eq!(l.vibe_dir(), PathBuf::from("/w/t/.vibe"));
        assert_eq!(l.agents_md(), PathBuf::from("/w/t/AGENTS.md"));
        assert_eq!(l.claude_md(), PathBuf::from("/w/t/CLAUDE.md"));
        assert_eq!(l.flow_link(), PathBuf::from("/w/t/.agents/flow"));
        assert_eq!(l.repo_dir("vibe"), PathBuf::from("/w/t/vibe"));
    }
}
