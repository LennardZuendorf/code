//! The one owner of the flow layout (FV-R1, design §Layout v2).
//!
//! Root order: `--root` → `CLAUDE_PROJECT_DIR` → `VIBE_ROOT` → the nearest
//! ancestor of the working directory holding `.vibe/` or `.git` → the working
//! directory. Data home: `--vibe-dir` → `<root>/.agents/flow` when it exists →
//! the legacy `<root>/.agents/skills/vibe` (read fallback during migration).
//!
//! Runtime state lives under `<root>/.vibe/run/`; nothing here reads or writes
//! a per-user directory.

use std::path::{Path, PathBuf};

/// Environment lookups, injected so resolution is testable without touching
/// the process environment.
pub trait Env {
    /// The value of `key`, or `None` when unset or empty.
    fn get(&self, key: &str) -> Option<String>;
}

/// The real process environment.
pub struct Process;

impl Env for Process {
    fn get(&self, key: &str) -> Option<String> {
        std::env::var(key).ok().filter(|value| !value.is_empty())
    }
}

/// The flow data the host binary embeds: maps a path relative to its embedded `skills/` tree
/// (`vibe/state-machine.json`, `spec/SKILL.md`, ...) to the file's bytes.
///
/// A repository without flow data of its own reads the machine, the policy and the skills from
/// here (ruling R31); data in the repository always wins.
#[derive(Clone, Copy)]
pub struct Embedded(pub fn(&str) -> Option<&'static [u8]>);

impl std::fmt::Debug for Embedded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Embedded")
    }
}

// Two embeddings are interchangeable: one binary has one table.
impl PartialEq for Embedded {
    fn eq(&self, _: &Embedded) -> bool {
        true
    }
}

impl Eq for Embedded {}

/// Every path the flow half reads or writes, resolved once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowPaths {
    root: PathBuf,
    data: PathBuf,
    legacy_data: PathBuf,
    /// `--vibe-dir` named the data home: it is used as given, never replaced.
    pinned: bool,
    embedded: Option<Embedded>,
    /// `$VIBE_SPEC_ROOT` as resolved against the project root: the spec half's
    /// explicit root, kept so flow's spec-less check sees the same authority.
    spec_root: Option<PathBuf>,
}

impl FlowPaths {
    /// Resolves the layout. `cwd` must be absolute; the marker search walks up
    /// from it.
    pub fn resolve(
        root_override: Option<&Path>,
        vibe_dir_override: Option<&Path>,
        cwd: &Path,
        env: &dyn Env,
    ) -> FlowPaths {
        let root = match root_override {
            Some(path) => absolute(cwd, path),
            None => resolve_root(cwd, env),
        };
        let spec_root = env
            .get("VIBE_SPEC_ROOT")
            .map(|value| absolute(&root, Path::new(&value)));
        let legacy_data = root.join(".agents").join("skills").join("vibe");
        let data = match vibe_dir_override {
            Some(path) => absolute(cwd, path),
            None => {
                let current = root.join(".agents").join("flow");
                if current.is_dir()
                    && (current.join("state-machine.json").is_file()
                        || !legacy_data.join("state-machine.json").is_file())
                {
                    current
                } else {
                    legacy_data.clone()
                }
            }
        };
        FlowPaths {
            root,
            data,
            legacy_data,
            pinned: vibe_dir_override.is_some(),
            embedded: None,
            spec_root,
        }
    }

    /// `$VIBE_SPEC_ROOT` resolved against the project root, when set.
    pub fn spec_root_env(&self) -> Option<&Path> {
        self.spec_root.as_deref()
    }

    /// The same layout, with `embedded` as the data home of a repository that has none.
    #[must_use]
    pub fn with_embedded(mut self, embedded: Embedded) -> FlowPaths {
        self.embedded = Some(embedded);
        self
    }

    /// True when the flow data comes from the binary: an embedding is set, `--vibe-dir` did
    /// not name a home, and the repository has no data home of its own.
    pub fn uses_embedded(&self) -> bool {
        self.embedded.is_some() && !self.pinned && !self.data.join("state-machine.json").exists()
    }

    /// The bytes of a data file (`state-machine.json`, `content/policy.json`, `SKILL.md`):
    /// the repository's own, else the embedded copy.
    pub fn read_data(&self, rel: &str) -> std::io::Result<Vec<u8>> {
        if let Some(embedded) = self.embedded.filter(|_| self.uses_embedded()) {
            return (embedded.0)(&format!("flow/{rel}"))
                .map(<[u8]>::to_vec)
                .ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!("{rel} is not embedded"),
                    )
                });
        }
        std::fs::read(self.data.join(rel))
    }

    /// The embedded `SKILL.md` of a skill, when the data comes from the binary.
    pub fn embedded_skill(&self, skill: &str) -> Option<String> {
        let embedded = self.embedded.filter(|_| self.uses_embedded())?;
        let bytes = (embedded.0)(&format!("{skill}/SKILL.md"))?;
        String::from_utf8(bytes.to_vec()).ok()
    }

    /// True when the repository itself carries flow: a state machine of its own or a cursor.
    /// Embedded data alone never turns the flow on in a repository.
    pub fn repo_has_flow(&self) -> bool {
        self.machine_path().is_file()
            || self.cursor_path().exists()
            || self.legacy_cursor_path().exists()
            || self.root.join(".agents/flow/state.json").exists()
    }

    /// True when the guard and the Stop gate may act: the legacy keystone script exists, or
    /// the data is embedded and the repository has a cursor. In-process either way.
    pub fn flow_enabled(&self) -> bool {
        self.detect_script().exists()
            || (self.uses_embedded()
                && (self.cursor_path().exists()
                    || self.legacy_cursor_path().exists()
                    || self.root.join(".agents/flow/state.json").exists()))
    }

    /// The project root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The shipped flow data home.
    pub fn data_dir(&self) -> &Path {
        &self.data
    }

    /// The legacy skill directory, read-only during migration.
    pub fn legacy_data_dir(&self) -> &Path {
        &self.legacy_data
    }

    /// `<data>/state-machine.json`.
    pub fn machine_path(&self) -> PathBuf {
        self.data.join("state-machine.json")
    }

    /// `<data>/content/policy.json`.
    pub fn policy_path(&self) -> PathBuf {
        self.data.join("content").join("policy.json")
    }

    /// `<data>/SKILL.md`.
    pub fn skill_path(&self) -> PathBuf {
        self.data.join("SKILL.md")
    }

    /// `<data>/scripts/detect-context.sh` — the hook keystone: the guard and
    /// the stop gate no-op when it is absent, and the guard's spawn fallback
    /// runs it.
    pub fn detect_script(&self) -> PathBuf {
        self.data.join("scripts").join("detect-context.sh")
    }

    /// `<data>/warnings.log` — the warnings relay the inject hook drains. With embedded data
    /// there is no data home to hold it, so it lives with the cursor, under
    /// `<root>/.vibe/run/flow/`.
    pub fn warnings_log(&self) -> PathBuf {
        if self.uses_embedded() {
            return self.root.join(".vibe/run/flow/warnings.log");
        }
        self.data.join("warnings.log")
    }

    /// The warnings relay to append to (`create`) or drain, or `None` when it must not be
    /// touched. With embedded data the log lives under `<root>/.vibe/run/flow/`: `.vibe`,
    /// `.vibe/run`, `.vibe/run/flow` and the log itself are `lstat`ed, and any link (or a log
    /// that is not a regular file) refuses the whole path, so a planted link can neither
    /// redirect a write nor have its target read or truncated. Missing directories are made one
    /// level at a time under a confirmed real parent, only when `create`. With repo data the
    /// path is [`FlowPaths::warnings_log`], unchanged.
    pub fn relay_log(&self, create: bool) -> Option<PathBuf> {
        if !self.uses_embedded() {
            return Some(self.warnings_log());
        }
        let mut dir = self.root.clone();
        for part in [".vibe", "run", "flow"] {
            dir.push(part);
            match std::fs::symlink_metadata(&dir) {
                Ok(meta) if meta.is_dir() => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound && create => {
                    std::fs::create_dir(&dir).ok()?;
                }
                _ => return None,
            }
        }
        let log = dir.join("warnings.log");
        match std::fs::symlink_metadata(&log) {
            Ok(meta) if meta.is_file() => Some(log),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound && create => Some(log),
            _ => None,
        }
    }

    /// The legacy evidence directory the frozen oracle's receipt tooth reads.
    pub fn legacy_evidence_dir(&self) -> PathBuf {
        if !self.legacy_cursor_path().exists() && self.root.join(".agents/flow/state.json").exists()
        {
            self.root.join(".agents/flow/evidence")
        } else {
            self.legacy_data.join("evidence")
        }
    }

    /// The posix-relative spelling of a sandbox path, `/`-joined, for the
    /// stop gate's own-runtime comparison.
    pub fn posix_relative(&self, path: &Path) -> String {
        let rel = path
            .strip_prefix(&self.root)
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|_| path.to_path_buf());
        rel.components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    }

    /// The cursor write path, always the new one.
    pub fn cursor_path(&self) -> PathBuf {
        self.run_dir().join("state.json")
    }

    /// The legacy cursor, a read fallback only.
    pub fn legacy_cursor_path(&self) -> PathBuf {
        self.legacy_data.join("state.json")
    }

    /// `.vibe/run/flow/ledger.jsonl`.
    pub fn ledger_path(&self) -> PathBuf {
        self.run_dir().join("ledger.jsonl")
    }

    /// `.vibe/run/inject/flow.json`.
    pub fn inject_path(&self) -> PathBuf {
        self.root
            .join(".vibe")
            .join("run")
            .join("inject")
            .join("flow.json")
    }

    /// `.vibe/providers/flow.json`.
    pub fn providers_path(&self) -> PathBuf {
        self.root.join(".vibe").join("providers").join("flow.json")
    }

    /// The evidence receipts directory.
    pub fn evidence_dir(&self) -> PathBuf {
        self.run_dir().join("evidence")
    }

    /// `.vibe/run/flow/reviews`, the review run store.
    pub fn reviews_dir(&self) -> PathBuf {
        self.run_dir().join("reviews")
    }

    fn run_dir(&self) -> PathBuf {
        self.root.join(".vibe").join("run").join("flow")
    }
}

/// `--root`/env values resolve against the working directory when relative.
/// A *rooted* path is kept exactly as given — `has_root`, not `is_absolute`:
/// on Windows `\explicit` is rooted but not absolute, and joining it to the
/// cwd would silently relocate it to that drive's root. `vibe-spec`'s
/// `hook::is_absolute` draws the same line (leading `/`, or `C:/`).
fn absolute(cwd: &Path, path: &Path) -> PathBuf {
    if path.has_root() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    }
}

fn resolve_root(cwd: &Path, env: &dyn Env) -> PathBuf {
    for key in ["CLAUDE_PROJECT_DIR", "VIBE_ROOT"] {
        if let Some(value) = env.get(key) {
            return absolute(cwd, Path::new(&value));
        }
    }
    let mut dir: &Path = cwd;
    loop {
        if dir.join(".vibe").exists() || dir.join(".git").exists() {
            return dir.to_path_buf();
        }
        match dir.parent() {
            Some(parent) => dir = parent,
            None => break,
        }
    }
    cwd.to_path_buf()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::{Embedded, Env, FlowPaths};
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn scratch(name: &str) -> vibe_core::testscratch::Scratch {
        vibe_core::testscratch::scratch("vibe-flow", name)
    }

    /// An absolute path as the *host* spells one. `Path::is_absolute` follows the running
    /// platform, so `/explicit` is a relative path on Windows: the resolver would join it onto
    /// the working directory, and the assertion would then compare the join against itself
    /// instead of pinning "an absolute override wins".
    fn abs(component: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:\\{component}"))
        } else {
            PathBuf::from(format!("/{component}"))
        }
    }

    struct Map(BTreeMap<String, String>);

    impl Map {
        fn new(pairs: &[(&str, &str)]) -> Map {
            Map(pairs
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect())
        }
    }

    impl Env for Map {
        fn get(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned().filter(|v| !v.is_empty())
        }
    }

    #[test]
    fn root_override_wins_over_everything() {
        let cwd = scratch("root-override");
        let explicit = abs("explicit");
        let from_project_dir = abs("env").to_string_lossy().to_string();
        let from_vibe_root = abs("vibe").to_string_lossy().to_string();
        let env = Map::new(&[
            ("CLAUDE_PROJECT_DIR", &from_project_dir),
            ("VIBE_ROOT", &from_vibe_root),
        ]);
        let paths = FlowPaths::resolve(Some(&explicit), None, &cwd, &env);
        assert_eq!(paths.root(), explicit);
    }

    /// The other half of the rule above: an override that is *not* absolute on this host
    /// resolves against the working directory. Pinned with a host-relative literal so the two
    /// branches stay distinguishable on every platform.
    #[test]
    fn a_relative_root_override_resolves_against_the_working_directory() {
        let cwd = scratch("relative-root");
        let env = Map::new(&[]);
        let paths = FlowPaths::resolve(Some(Path::new("nested")), None, &cwd, &env);
        assert_eq!(paths.root(), cwd.join("nested"));
    }

    #[test]
    fn claude_project_dir_beats_vibe_root() {
        let cwd = scratch("env-order");
        let from_env = abs("env");
        let spelled = from_env.to_string_lossy().to_string();
        let env = Map::new(&[("CLAUDE_PROJECT_DIR", &spelled), ("VIBE_ROOT", "/vibe")]);
        assert_eq!(FlowPaths::resolve(None, None, &cwd, &env).root(), from_env);
    }

    #[test]
    fn vibe_root_is_used_when_claude_project_dir_is_absent() {
        let cwd = scratch("vibe-root");
        let from_env = abs("vibe");
        let spelled = from_env.to_string_lossy().to_string();
        let env = Map::new(&[("VIBE_ROOT", &spelled)]);
        assert_eq!(FlowPaths::resolve(None, None, &cwd, &env).root(), from_env);
    }

    #[test]
    fn empty_env_values_are_ignored() {
        let cwd = scratch("empty-env");
        fs::create_dir_all(cwd.join(".git")).expect("git marker");
        let env = Map::new(&[("CLAUDE_PROJECT_DIR", ""), ("VIBE_ROOT", "")]);
        assert_eq!(
            FlowPaths::resolve(None, None, &cwd, &env).root(),
            cwd.to_path_buf()
        );
    }

    #[test]
    fn marker_search_finds_the_nearest_ancestor_with_git() {
        let top = scratch("markers");
        fs::create_dir_all(top.join(".git")).expect("git marker");
        let nested = top.join("a").join("b");
        fs::create_dir_all(&nested).expect("nested");
        let env = Map::new(&[]);
        assert_eq!(
            FlowPaths::resolve(None, None, &nested, &env).root(),
            top.to_path_buf()
        );
    }

    #[test]
    fn marker_search_prefers_a_dot_vibe_marker() {
        let top = scratch("dot-vibe");
        fs::create_dir_all(top.join(".git")).expect("git marker");
        let nested = top.join("a");
        fs::create_dir_all(nested.join(".vibe")).expect("vibe marker");
        let env = Map::new(&[]);
        assert_eq!(FlowPaths::resolve(None, None, &nested, &env).root(), nested);
    }

    #[test]
    fn with_no_marker_the_working_directory_is_the_root() {
        let cwd = scratch("no-marker");
        let env = Map::new(&[]);
        assert_eq!(
            FlowPaths::resolve(None, None, &cwd, &env).root(),
            cwd.to_path_buf()
        );
    }

    #[test]
    fn data_home_prefers_agents_flow_then_falls_back_to_the_legacy_skill() {
        let root = scratch("data-home");
        let env = Map::new(&[]);
        let legacy = root.join(".agents").join("skills").join("vibe");
        let paths = FlowPaths::resolve(Some(&root), None, &root, &env);
        assert_eq!(paths.data_dir(), legacy);
        assert_eq!(paths.legacy_data_dir(), legacy);

        fs::create_dir_all(root.join(".agents").join("flow")).expect("flow data home");
        fs::write(root.join(".agents/flow/state-machine.json"), "{}").unwrap();
        let paths = FlowPaths::resolve(Some(&root), None, &root, &env);
        assert_eq!(paths.data_dir(), root.join(".agents").join("flow"));
        assert_eq!(paths.legacy_data_dir(), legacy);
    }

    #[test]
    fn vibe_dir_override_wins_over_both_data_homes() {
        let root = scratch("vibe-dir");
        fs::create_dir_all(root.join(".agents").join("flow")).expect("flow data home");
        let pinned = abs("pinned");
        let env = Map::new(&[]);
        let paths = FlowPaths::resolve(Some(&root), Some(&pinned), &root, &env);
        assert_eq!(paths.data_dir(), pinned);
    }

    #[test]
    fn every_accessor_lands_under_the_root() {
        let root = scratch("accessors");
        let env = Map::new(&[]);
        let paths = FlowPaths::resolve(Some(&root), None, &root, &env);
        let run = root.join(".vibe").join("run").join("flow");
        assert_eq!(paths.cursor_path(), run.join("state.json"));
        assert_eq!(paths.ledger_path(), run.join("ledger.jsonl"));
        assert_eq!(paths.evidence_dir(), run.join("evidence"));
        assert_eq!(
            paths.inject_path(),
            root.join(".vibe")
                .join("run")
                .join("inject")
                .join("flow.json")
        );
        assert_eq!(
            paths.providers_path(),
            root.join(".vibe").join("providers").join("flow.json")
        );
        assert_eq!(
            paths.legacy_cursor_path(),
            root.join(".agents")
                .join("skills")
                .join("vibe")
                .join("state.json")
        );
    }

    fn embedded_table(rel: &str) -> Option<&'static [u8]> {
        (rel == "flow/state-machine.json").then_some(b"{\"from\":\"binary\"}".as_slice())
    }

    #[test]
    fn embedded_data_serves_a_repo_without_a_data_home() {
        let root = scratch("embedded-fallback");
        let paths = FlowPaths::resolve(Some(&root), None, &root, &Map::new(&[]))
            .with_embedded(Embedded(embedded_table));
        assert!(paths.uses_embedded());
        assert_eq!(
            paths.read_data("state-machine.json").unwrap(),
            b"{\"from\":\"binary\"}"
        );
        assert_eq!(
            paths.read_data("content/policy.json").unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        // The embedding alone never turns the flow on: that takes a cursor.
        assert!(!paths.repo_has_flow());
        assert!(!paths.flow_enabled());
        fs::create_dir_all(root.join(".vibe/run/flow")).unwrap();
        fs::write(root.join(".vibe/run/flow/state.json"), "{}").unwrap();
        assert!(paths.repo_has_flow());
        assert!(paths.flow_enabled());
    }

    #[test]
    fn tooling_skill_reliability_5_empty_data_and_flow_cursor() {
        let root = scratch("empty-flow-router");
        fs::create_dir_all(root.join(".agents/flow")).unwrap();
        fs::create_dir_all(root.join(".agents/skills/vibe")).unwrap();
        fs::write(root.join(".agents/skills/vibe/SKILL.md"), "router").unwrap();
        let paths = FlowPaths::resolve(Some(&root), None, &root, &Map::new(&[]))
            .with_embedded(Embedded(embedded_table));
        assert!(paths.uses_embedded());
        fs::write(
            root.join(".agents/flow/state.json"),
            "{\"flow\":\"quick\",\"phase\":\"verify\"}",
        )
        .unwrap();
        assert_eq!(
            crate::cursor::read_cursor(&paths).unwrap().state,
            "quick.verify"
        );
        assert_eq!(
            paths.legacy_evidence_dir(),
            root.join(".agents/flow/evidence")
        );
    }

    #[test]
    fn repo_data_and_a_pinned_home_win_over_the_embedded_data() {
        let root = scratch("embedded-loses");
        let env = Map::new(&[]);
        let data = root.join(".agents").join("flow");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("state-machine.json"), "{\"from\":\"repo\"}").unwrap();
        let paths = FlowPaths::resolve(Some(&root), None, &root, &env)
            .with_embedded(Embedded(embedded_table));
        assert!(!paths.uses_embedded());
        assert_eq!(
            paths.read_data("state-machine.json").unwrap(),
            b"{\"from\":\"repo\"}"
        );
        // `--vibe-dir` to a directory that does not exist is an error to see, not a fallback.
        let pinned = root.join("nowhere");
        let paths = FlowPaths::resolve(Some(&root), Some(&pinned), &root, &env)
            .with_embedded(Embedded(embedded_table));
        assert!(!paths.uses_embedded());
        assert!(paths.read_data("state-machine.json").is_err());
    }
}
