//! `<repo>/.vibe/run/install-state.json`: what `vibe install --local` did in one repository.
//!
//! Each record is one action. `vibe uninstall --local` reverses these and nothing else.
//!
//! - `plugin`: a plugin install through a host CLI. The action itself (marketplace, plugin id,
//!   scope) stays in the global state under `key`: a host keeps one marketplace registration
//!   per user, so its removal has to see every scope's records, not this repository's alone.
//! - `file`: a plugin file vibe wrote (OpenCode's `.opencode/plugins/vibe.ts`), recorded in the
//!   global state under `key`.
//! - `config`: a marked block in a host's project config (Codex), recorded in the global
//!   state under `key`.
//! - `block`: the managed `vibe:instructions` block of `AGENTS.md`; `created` says vibe made
//!   the file.
//! - `lines`: the exact lines vibe appended to `.gitignore`.
//! - `setting`: a key vibe set in a repository settings file (`path` relative to the repo, JSON
//!   `pointer`, the `value` it set); `created` says vibe made the file.
//! - `cursor`: the flow cursor vibe seeded. Reported at uninstall, never removed: it is the
//!   user's runtime state from the first transition on.
//! - `spec-mode`: the `specMode` key vibe added to `.vibe/spec.json`; reversed at uninstall.
//!
//! Links (the `vibe-spec` and `vibe-flow` multicall links beside the binary) and MCP servers
//! are user-level effects with their own records in the global state, so they are not repeated
//! here.
use std::fs;
use std::path::{Component, Path, PathBuf};

use vibe_core::json::{self, Object, Value};

use crate::paths::Paths;

/// The record file of the repository `repo`.
pub fn file(repo: &Path) -> PathBuf {
    repo.join(".vibe").join("run").join("install-state.json")
}

/// Where installs before the layout move kept the record file. Read as a fallback and removed
/// once the record has been saved at [`file`]; never written.
fn legacy_file(repo: &Path) -> PathBuf {
    repo.join(".vibe").join("install-state.json")
}

/// True when `path` is a non-empty relative path of plain names: no root, no `..`, no `.`.
fn repo_relative(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

/// What one record is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A plugin install through a host CLI.
    Plugin,
    /// A plugin file.
    File,
    /// A block in a host's project config.
    Config,
    /// The managed block of `AGENTS.md`.
    Block,
    /// Lines appended to `.gitignore`.
    Lines,
    /// The seeded flow cursor.
    Cursor,
    /// The `specMode` key added to `.vibe/spec.json`.
    SpecMode,
    /// A key vibe set in a repository settings file.
    Setting,
}

impl Kind {
    fn id(self) -> &'static str {
        match self {
            Kind::Plugin => "plugin",
            Kind::File => "file",
            Kind::Config => "config",
            Kind::Block => "block",
            Kind::Lines => "lines",
            Kind::Cursor => "cursor",
            Kind::SpecMode => "spec-mode",
            Kind::Setting => "setting",
        }
    }

    fn parse(s: &str) -> Option<Kind> {
        [
            Kind::Plugin,
            Kind::File,
            Kind::Config,
            Kind::Block,
            Kind::Lines,
            Kind::Cursor,
            Kind::SpecMode,
            Kind::Setting,
        ]
        .into_iter()
        .find(|k| k.id() == s)
    }
}

/// One recorded action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// What the action is.
    pub kind: Kind,
    /// The host of a `plugin`, `file` or `config` record.
    pub host: Option<String>,
    /// The global-state key of a `plugin`, `file` or `config` record.
    pub key: Option<String>,
    /// The repository-relative path of a `block`, `lines` or `cursor` record.
    pub path: Option<String>,
    /// The lines of a `lines` record.
    pub lines: Vec<String>,
    /// True when vibe created the file of a `block`, `lines` or `setting` record.
    pub created: bool,
    /// The JSON pointer of a `setting` record.
    pub pointer: Option<String>,
    /// The value a `setting` record set.
    pub value: Option<String>,
}

impl Record {
    fn blank(kind: Kind) -> Record {
        Record {
            kind,
            host: None,
            key: None,
            path: None,
            lines: Vec::new(),
            created: false,
            pointer: None,
            value: None,
        }
    }

    /// A record that points at the global state: `plugin`, `file` or `config`.
    pub fn global(kind: Kind, host: &str, key: &str) -> Record {
        Record {
            host: Some(host.to_string()),
            key: Some(key.to_string()),
            ..Record::blank(kind)
        }
    }

    /// The managed `AGENTS.md` block at `path`.
    pub fn block(path: &str, created: bool) -> Record {
        Record {
            path: Some(path.to_string()),
            created,
            ..Record::blank(Kind::Block)
        }
    }

    /// Lines vibe appended to `path`.
    pub fn lines(path: &str, lines: Vec<String>, created: bool) -> Record {
        Record {
            path: Some(path.to_string()),
            lines,
            created,
            ..Record::blank(Kind::Lines)
        }
    }

    /// The cursor vibe seeded at `path`.
    pub fn cursor(path: &str) -> Record {
        Record {
            path: Some(path.to_string()),
            ..Record::blank(Kind::Cursor)
        }
    }

    /// The `specMode` key vibe added to `path`; `created` says vibe made the file too.
    pub fn spec_mode(created: bool) -> Record {
        Record {
            path: Some(".vibe/spec.json".to_string()),
            created,
            ..Record::blank(Kind::SpecMode)
        }
    }

    /// The key at `pointer` that vibe set to `value` in the repository file `path`.
    pub fn setting(path: &str, pointer: &str, value: &str, created: bool) -> Record {
        Record {
            path: Some(path.to_string()),
            pointer: Some(pointer.to_string()),
            value: Some(value.to_string()),
            created,
            ..Record::blank(Kind::Setting)
        }
    }

    fn to_value(&self) -> Value {
        let mut o = Object::new();
        o.insert("kind", Value::str(self.kind.id()));
        if let Some(h) = &self.host {
            o.insert("host", Value::str(h));
        }
        if let Some(k) = &self.key {
            o.insert("key", Value::str(k));
        }
        if let Some(p) = &self.path {
            o.insert("path", Value::str(p));
        }
        if !self.lines.is_empty() {
            o.insert(
                "lines",
                Value::Array(self.lines.iter().map(|l| Value::str(l)).collect()),
            );
        }
        if let Some(p) = &self.pointer {
            o.insert("pointer", Value::str(p));
        }
        if let Some(v) = &self.value {
            o.insert("value", Value::str(v));
        }
        if self.created {
            o.insert("created", Value::Bool(true));
        }
        Value::Object(o)
    }

    fn from_value(v: &Value) -> Result<Record, String> {
        let text = |k: &str| v.path(&[k]).and_then(Value::as_str).map(str::to_string);
        let kind = text("kind")
            .and_then(|k| Kind::parse(&k))
            .ok_or("a record needs a known \"kind\"")?;
        let lines = match v.path(&["lines"]) {
            None => Vec::new(),
            Some(l) => l
                .as_array()
                .ok_or("\"lines\" must be an array")?
                .iter()
                .map(|s| {
                    s.as_str()
                        .map(str::to_string)
                        .ok_or("\"lines\" must hold strings")
                })
                .collect::<Result<Vec<_>, _>>()?,
        };
        if let Some(path) = text("path")
            && !repo_relative(&path)
        {
            return Err(format!(
                "a \"{}\" record has the path {path:?}, which is not a path inside the repository",
                kind.id()
            ));
        }
        let rec = Record {
            kind,
            host: text("host"),
            key: text("key"),
            path: text("path"),
            lines,
            created: matches!(v.path(&["created"]), Some(Value::Bool(true))),
            pointer: text("pointer"),
            value: text("value"),
        };
        let complete = match kind {
            Kind::Plugin | Kind::File | Kind::Config => rec.host.is_some() && rec.key.is_some(),
            Kind::Block | Kind::Cursor | Kind::SpecMode => rec.path.is_some(),
            Kind::Lines => rec.path.is_some() && !rec.lines.is_empty(),
            Kind::Setting => rec.path.is_some() && rec.pointer.is_some() && rec.value.is_some(),
        };
        if complete {
            Ok(rec)
        } else {
            Err(format!("a \"{}\" record is missing a field", kind.id()))
        }
    }
}

/// The records of one repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalState {
    /// The recorded actions, in the order they were made.
    pub records: Vec<Record>,
}

impl LocalState {
    /// Adds `record` unless an equal one is there. A `lines` record of the same file extends
    /// the earlier one.
    pub fn add(&mut self, record: Record) {
        if matches!(record.kind, Kind::Block | Kind::Cursor | Kind::SpecMode)
            && let Some(old) = self
                .records
                .iter_mut()
                .find(|r| r.kind == record.kind && r.path == record.path)
        {
            old.created |= record.created;
            return;
        }
        if record.kind == Kind::Lines
            && let Some(old) = self
                .records
                .iter_mut()
                .find(|r| r.kind == Kind::Lines && r.path == record.path)
        {
            for l in record.lines {
                if !old.lines.contains(&l) {
                    old.lines.push(l);
                }
            }
            old.created |= record.created;
            return;
        }
        if !self.records.contains(&record) {
            self.records.push(record);
        }
    }

    /// The pretty JSON form, ending in a newline.
    pub fn to_text(&self) -> String {
        let mut o = Object::new();
        o.insert("v", json::parse("1").unwrap_or(Value::Null));
        o.insert(
            "records",
            Value::Array(self.records.iter().map(Record::to_value).collect()),
        );
        let mut text = json::to_pretty(&Value::Object(o));
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text
    }

    fn parse(text: &str) -> Result<LocalState, String> {
        let root = json::parse(text).map_err(|e| e.to_string())?;
        match root.path(&["v"]) {
            Some(Value::Number(n)) if n.as_str() == "1" => {}
            _ => return Err("unsupported install-state version".to_string()),
        }
        let list = root
            .path(&["records"])
            .and_then(Value::as_array)
            .ok_or("\"records\" must be an array")?;
        let records = list
            .iter()
            .map(Record::from_value)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(LocalState { records })
    }
}

/// Refuses a record file whose directory is a link or leaves the repository: the file is
/// repository content and must not steer a read or a write elsewhere.
fn guarded(paths: &Paths, repo: &Path) -> Result<PathBuf, String> {
    let dir = repo.join(".vibe");
    if fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!("{} is a symlink \u{2014} not used", dir.display()));
    }
    let path = file(repo);
    paths.guard_parent(&path)?;
    Ok(path)
}

/// Reads and parses one record file. `Ok(None)` when it does not exist.
fn read_state(paths: &Paths, path: &Path) -> Result<Option<LocalState>, String> {
    paths.guard_parent(path)?;
    let shown = path.display();
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{shown}: {e}")),
        Ok(m) if m.file_type().is_symlink() => {
            return Err(format!("{shown} is a symlink \u{2014} not read"));
        }
        Ok(_) => {}
    }
    let bytes = fs::read(path).map_err(|e| format!("{shown}: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{shown}: not valid UTF-8"))?;
    LocalState::parse(&text)
        .map(Some)
        .map_err(|e| format!("{shown}: {e}"))
}

/// Loads the records of `repo`: the current path first, then the pre-layout one. `Ok(None)` when
/// neither file exists; a file that cannot be read or parsed is an error, never an empty list.
pub fn load(paths: &Paths, repo: &Path) -> Result<Option<LocalState>, String> {
    guarded(paths, repo)?;
    if let Some(state) = read_state(paths, &file(repo))? {
        return Ok(Some(state));
    }
    read_state(paths, &legacy_file(repo))
}

/// Removes the pre-layout record file once the current one holds. A non-regular file there is not
/// a record this module wrote, so it is left alone.
fn remove_legacy(repo: &Path) -> Result<(), String> {
    let legacy = legacy_file(repo);
    match fs::symlink_metadata(&legacy) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", legacy.display())),
        Ok(m) if !m.file_type().is_file() => Ok(()),
        Ok(_) => fs::remove_file(&legacy).map_err(|e| format!("{}: {e}", legacy.display())),
    }
}

/// Writes the records of `repo` atomically, then removes the pre-layout file if one is still
/// there. An empty list removes the file instead (and the legacy one).
pub fn save(paths: &Paths, repo: &Path, state: &LocalState) -> Result<(), String> {
    let path = guarded(paths, repo)?;
    if state.records.is_empty() {
        return match fs::remove_file(&path) {
            Ok(()) => remove_legacy(repo),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => remove_legacy(repo),
            Err(e) => Err(format!("{}: {e}", path.display())),
        };
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    vibe_core::fs::write_atomic(&path, state.to_text().as_bytes()).map_err(|e| e.to_string())?;
    remove_legacy(repo)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn records_round_trip() {
        let mut s = LocalState::default();
        s.add(Record::global(Kind::Plugin, "claude", "claude@/r"));
        s.add(Record::block("AGENTS.md", true));
        s.add(Record::lines(
            ".gitignore",
            vec![".vibe/run/".into()],
            false,
        ));
        s.add(Record::lines(
            ".gitignore",
            vec![".vibe/run/".into(), ".vibe/run/last-inject".into()],
            false,
        ));
        s.add(Record::cursor(".vibe/run/flow/state.json"));
        assert_eq!(s.records.len(), 4);
        assert_eq!(s.records[2].lines.len(), 2);
        let back = LocalState::parse(&s.to_text()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn setting_record_round_trips() {
        let ptr = "/pluginConfigs/cc-plugin-agents-md@builtin/options/instructionFiles";
        let mut s = LocalState::default();
        s.add(Record::setting(
            ".claude/settings.json",
            ptr,
            "claude-md-and-agents-md",
            true,
        ));
        let back = LocalState::parse(&s.to_text()).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.records[0].pointer.as_deref(), Some(ptr));
        assert!(back.records[0].created);
    }

    #[test]
    fn a_setting_record_without_its_fields_is_refused() {
        for bad in [
            r#"{"v":1,"records":[{"kind":"setting","pointer":"/a","value":"x"}]}"#,
            r#"{"v":1,"records":[{"kind":"setting","path":"s.json","value":"x"}]}"#,
            r#"{"v":1,"records":[{"kind":"setting","path":"s.json","pointer":"/a"}]}"#,
        ] {
            assert!(LocalState::parse(bad).unwrap_err().contains("missing"));
        }
    }

    #[test]
    fn a_record_without_its_fields_is_refused() {
        let bad = r#"{"v":1,"records":[{"kind":"block"}]}"#;
        assert!(LocalState::parse(bad).unwrap_err().contains("missing"));
        let unknown = r#"{"v":1,"records":[{"kind":"nope"}]}"#;
        assert!(LocalState::parse(unknown).is_err());
        assert!(LocalState::parse(r#"{"v":2,"records":[]}"#).is_err());
    }
}
