//! The workspace registry, `<store>/workspaces.json` (design §5.2).
//!
//! The file is strict: unknown fields, relative or `..` paths and duplicate ids are errors, and
//! a file that fails to parse is never overwritten. Writers take `<store>/workspaces.lock`
//! before reading, then replace the file atomically.
use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};
use vibe_core::lock::{Acquired, Lock, STALE};

use super::id;
use crate::paths::Paths;

/// Lock attempts before `update` gives up; one attempt every [`LOCK_WAIT`].
const LOCK_TRIES: u32 = 200;
/// The wait between lock attempts.
const LOCK_WAIT: Duration = Duration::from_millis(10);

/// How far a workspace got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Intent recorded; worktrees or bootstrap may be missing.
    Creating,
    /// Created and bootstrapped.
    Ready,
}

impl State {
    fn as_str(self) -> &'static str {
        match self {
            State::Creating => "creating",
            State::Ready => "ready",
        }
    }

    fn parse(s: &str) -> Option<State> {
        match s {
            "creating" => Some(State::Creating),
            "ready" => Some(State::Ready),
            _ => None,
        }
    }
}

/// One repository in a workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    /// The folder name inside the workspace root.
    pub name: String,
    /// The vibe-spec project id.
    pub project: String,
    /// The ref the worktree branch was cut from.
    pub base: String,
    /// The worktree path.
    pub path: PathBuf,
    /// The project's spec storage mode.
    pub spec_mode: String,
    /// The repository's main checkout.
    pub main_checkout: PathBuf,
}

/// One task workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The workspace id.
    pub id: String,
    /// The workspace root.
    pub root: PathBuf,
    /// The branch every repository is on.
    pub branch: String,
    /// Creation time, RFC 3339 UTC, supplied by the caller.
    pub created: String,
    /// How far creation got.
    pub state: State,
    /// The repositories, primary first.
    pub repos: Vec<Repo>,
}

/// Every workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registry {
    /// The entries, in creation order.
    pub workspaces: Vec<Entry>,
}

impl Registry {
    /// The entry with `id`.
    pub fn find(&self, id: &str) -> Option<&Entry> {
        self.workspaces.iter().find(|e| e.id == id)
    }

    /// The entry with `id`, for changing.
    pub fn find_mut(&mut self, id: &str) -> Option<&mut Entry> {
        self.workspaces.iter_mut().find(|e| e.id == id)
    }
}

/// The registry file.
pub fn file(paths: &Paths) -> PathBuf {
    paths.store.join("workspaces.json")
}

/// The registry lock file.
pub fn lock_file(paths: &Paths) -> PathBuf {
    paths.store.join("workspaces.lock")
}

/// Reads the registry; an absent file is an empty registry.
pub fn load(paths: &Paths) -> Result<Registry, String> {
    let path = file(paths);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(format!("{}: not a regular file", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Registry::default()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Changes the registry under the lock.
///
/// The lock is taken before the file is read, so `f` sees the latest state. `f` errors, and
/// files that fail to parse, leave the file untouched.
pub fn update<T>(
    paths: &Paths,
    f: impl FnOnce(&mut Registry) -> Result<T, String>,
) -> Result<T, String> {
    let lock_path = lock_file(paths);
    let _held = acquire(&lock_path)?;
    let mut registry = load(paths)?;
    let out = f(&mut registry)?;
    let bytes = render(&registry)?;
    let path = file(paths);
    vibe_core::fs::write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
    Ok(out)
}

/// The entry `id` as it is now, read under the registry lock, which is released before this
/// returns. Slow work that follows must not hold that lock: other writers give up on it after
/// about two seconds.
pub fn find_locked(paths: &Paths, id: &str) -> Result<Option<Entry>, String> {
    let _held = acquire(&lock_file(paths))?;
    Ok(load(paths)?.find(id).cloned())
}

fn acquire(path: &Path) -> Result<Lock, String> {
    for _ in 0..LOCK_TRIES {
        match Lock::acquire(path, STALE).map_err(|e| e.to_string())? {
            Acquired::Got(lock) => return Ok(lock),
            Acquired::Busy => std::thread::sleep(LOCK_WAIT),
        }
    }
    Err(format!(
        "{}: workspace registry is locked; verify the holder before manual recovery",
        path.display()
    ))
}

/// Parses and validates registry text.
pub fn parse(text: &str) -> Result<Registry, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
    from_value(&value)
}

/// Serialises a registry after validating it, so an invalid registry is never written.
pub fn render(registry: &Registry) -> Result<Vec<u8>, String> {
    let workspaces = registry
        .workspaces
        .iter()
        .map(entry_value)
        .collect::<Result<Vec<_>, _>>()?;
    let value = json!({"v": 1, "workspaces": workspaces});
    from_value(&value)?;
    let mut bytes = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn path_str(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| format!("{}: path is not valid UTF-8", path.display()))
}

fn entry_value(e: &Entry) -> Result<Value, String> {
    let repos = e
        .repos
        .iter()
        .map(|r| {
            Ok(json!({
                "name": r.name,
                "project": r.project,
                "base": r.base,
                "path": path_str(&r.path)?,
                "spec_mode": r.spec_mode,
                "main_checkout": path_str(&r.main_checkout)?,
            }))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(json!({
        "id": e.id,
        "root": path_str(&e.root)?,
        "branch": e.branch,
        "created": e.created,
        "state": e.state.as_str(),
        "repos": repos,
    }))
}

fn object<'a>(v: &'a Value, what: &str, fields: &[&str]) -> Result<&'a Map<String, Value>, String> {
    let obj = v
        .as_object()
        .ok_or_else(|| format!("{what}: expected an object"))?;
    if let Some(key) = obj.keys().find(|k| !fields.contains(&k.as_str())) {
        return Err(format!("{what}: unknown field {key:?}"));
    }
    Ok(obj)
}

fn text(obj: &Map<String, Value>, what: &str, key: &str) -> Result<String, String> {
    obj.get(key)
        .ok_or_else(|| format!("{what}: missing {key}"))?
        .as_str()
        .filter(|s| !s.trim().is_empty() && !s.contains('\0'))
        .map(str::to_owned)
        .ok_or_else(|| format!("{what}: {key} must be a non-empty string"))
}

fn abs_path(obj: &Map<String, Value>, what: &str, key: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(text(obj, what, key)?);
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!(
            "{what}: {key} must be an absolute path without '..'"
        ));
    }
    Ok(path)
}

fn from_value(v: &Value) -> Result<Registry, String> {
    let root = object(v, "registry", &["v", "workspaces"])?;
    if root.get("v").and_then(Value::as_u64) != Some(1) {
        return Err("registry: v must be 1".to_string());
    }
    let list = root
        .get("workspaces")
        .and_then(Value::as_array)
        .ok_or_else(|| "registry: workspaces must be an array".to_string())?;
    let mut seen = BTreeSet::new();
    let mut workspaces = Vec::new();
    for item in list {
        let entry = entry_from(item)?;
        if !seen.insert(entry.id.clone()) {
            return Err(format!("registry: duplicate workspace id {:?}", entry.id));
        }
        workspaces.push(entry);
    }
    Ok(Registry { workspaces })
}

fn entry_from(v: &Value) -> Result<Entry, String> {
    let obj = object(
        v,
        "workspace",
        &["id", "root", "branch", "created", "state", "repos"],
    )?;
    let id = text(obj, "workspace", "id")?;
    id::validate(&id)?;
    let what = format!("workspace {id:?}");
    let state_text = text(obj, &what, "state")?;
    let state =
        State::parse(&state_text).ok_or_else(|| format!("{what}: unknown state {state_text:?}"))?;
    let repos_value = obj
        .get("repos")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{what}: repos must be an array"))?;
    let mut names = BTreeSet::new();
    let mut repos = Vec::new();
    for item in repos_value {
        let repo = repo_from(item, &what)?;
        if !names.insert(repo.name.clone()) {
            return Err(format!("{what}: duplicate repo name {:?}", repo.name));
        }
        repos.push(repo);
    }
    Ok(Entry {
        root: abs_path(obj, &what, "root")?,
        branch: text(obj, &what, "branch")?,
        created: text(obj, &what, "created")?,
        id,
        state,
        repos,
    })
}

fn repo_from(v: &Value, ws: &str) -> Result<Repo, String> {
    let what = format!("{ws} repo");
    let obj = object(
        v,
        &what,
        &[
            "name",
            "project",
            "base",
            "path",
            "spec_mode",
            "main_checkout",
        ],
    )?;
    let name = text(obj, &what, "name")?;
    if name == "." || name == ".." || name.contains(['/', '\\']) {
        return Err(format!("{what}: name {name:?} is not a folder name"));
    }
    Ok(Repo {
        project: text(obj, &what, "project")?,
        base: text(obj, &what, "base")?,
        path: abs_path(obj, &what, "path")?,
        spec_mode: text(obj, &what, "spec_mode")?,
        main_checkout: abs_path(obj, &what, "main_checkout")?,
        name,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use vibe_core::dirs::Env;
    use vibe_core::testscratch::scratch;

    fn paths(root: &Path) -> Paths {
        let env = Env::new(
            [
                ("HOME".to_string(), root.display().to_string()),
                (
                    "VIBE_STORE".to_string(),
                    root.join("store").display().to_string(),
                ),
            ],
            false,
        );
        Paths::from_env(&env).unwrap()
    }

    fn repo(name: &str) -> Repo {
        Repo {
            name: name.to_string(),
            project: "p1".to_string(),
            base: "main".to_string(),
            path: PathBuf::from(format!("/w/t/{name}")),
            spec_mode: "repo-first".to_string(),
            main_checkout: PathBuf::from(format!("/src/{name}")),
        }
    }

    fn entry(id: &str) -> Entry {
        Entry {
            id: id.to_string(),
            root: PathBuf::from(format!("/w/{id}")),
            branch: format!("task/{id}"),
            created: "2026-11-29T10:00:00Z".to_string(),
            state: State::Creating,
            repos: vec![repo("a"), repo("b")],
        }
    }

    /// A valid registry text; tests mutate one field of the parsed value.
    fn valid_value() -> Value {
        serde_json::from_slice(
            &render(&Registry {
                workspaces: vec![entry("one")],
            })
            .unwrap(),
        )
        .unwrap()
    }

    fn rejects(v: &Value) -> String {
        parse(&v.to_string()).unwrap_err()
    }

    #[test]
    fn load_absent_is_empty() {
        let dir = scratch("vibe", "reg-absent");
        assert_eq!(load(&paths(&dir)).unwrap(), Registry::default());
    }

    #[test]
    fn roundtrip_preserves_entries() {
        let dir = scratch("vibe", "reg-roundtrip");
        let p = paths(&dir);
        let mut ready = entry("two");
        ready.state = State::Ready;
        let want = Registry {
            workspaces: vec![entry("one"), ready],
        };
        update(&p, |r| {
            *r = want.clone();
            Ok(())
        })
        .unwrap();
        let got = load(&p).unwrap();
        assert_eq!(got, want);
        assert_eq!(got.find("two").unwrap().state, State::Ready);
        assert!(got.find("three").is_none());
        assert!(file(&p).starts_with(&p.store));
    }

    #[test]
    fn rejects_unknown_field() {
        let mut top = valid_value();
        top["extra"] = json!(1);
        assert!(rejects(&top).contains("unknown field"));
        let mut ws = valid_value();
        ws["workspaces"][0]["extra"] = json!(1);
        assert!(rejects(&ws).contains("unknown field"));
        let mut repo = valid_value();
        repo["workspaces"][0]["repos"][0]["extra"] = json!(1);
        assert!(rejects(&repo).contains("unknown field"));
    }

    #[test]
    fn rejects_relative_or_dotdot_path() {
        for (path, key) in [
            ("rel/x", "root"),
            ("/a/../b", "root"),
            ("", "root"),
            ("rel", "path"),
            ("/a/../b", "path"),
            ("rel", "main_checkout"),
            ("/a/../b", "main_checkout"),
        ] {
            let mut v = valid_value();
            if key == "root" {
                v["workspaces"][0]["root"] = json!(path);
            } else {
                v["workspaces"][0]["repos"][0][key] = json!(path);
            }
            let err = rejects(&v);
            assert!(err.contains(key), "{path:?} {key}: {err}");
        }
        let mut nul = valid_value();
        nul["workspaces"][0]["root"] = json!("/a\0b");
        assert!(parse(&nul.to_string()).is_err());
    }

    #[test]
    fn rejects_duplicate_id() {
        let mut v = valid_value();
        let again = v["workspaces"][0].clone();
        v["workspaces"].as_array_mut().unwrap().push(again);
        assert!(rejects(&v).contains("duplicate workspace id"));
    }

    #[test]
    fn rejects_other_invalid_values() {
        let mut v = valid_value();
        v["v"] = json!(2);
        assert!(rejects(&v).contains("v must be 1"));
        let mut v = valid_value();
        v["workspaces"][0]["state"] = json!("done");
        assert!(rejects(&v).contains("unknown state"));
        let mut v = valid_value();
        v["workspaces"][0]["id"] = json!("A/b");
        assert!(parse(&v.to_string()).is_err());
        let mut v = valid_value();
        v["workspaces"][0]["repos"][1]["name"] = json!("a");
        assert!(rejects(&v).contains("duplicate repo name"));
        let mut v = valid_value();
        v["workspaces"][0]["repos"][0]["name"] = json!("x/y");
        assert!(rejects(&v).contains("folder name"));
        let mut v = valid_value();
        v["workspaces"][0].as_object_mut().unwrap().remove("branch");
        assert!(rejects(&v).contains("missing branch"));
    }

    #[test]
    fn render_refuses_an_invalid_registry() {
        let mut bad = entry("one");
        bad.root = PathBuf::from("relative");
        let err = render(&Registry {
            workspaces: vec![bad],
        })
        .unwrap_err();
        assert!(err.contains("root"), "{err}");
    }

    #[test]
    fn corrupt_file_is_error_and_untouched() {
        let dir = scratch("vibe", "reg-corrupt");
        let p = paths(&dir);
        fs::create_dir_all(&p.store).unwrap();
        for text in ["{not json", r#"{"v":1,"workspaces":[],"zzz":true}"#] {
            fs::write(file(&p), text).unwrap();
            assert!(load(&p).is_err());
            let mut called = false;
            let err = update(&p, |_| {
                called = true;
                Ok(())
            })
            .unwrap_err();
            assert!(err.contains("workspaces.json"), "{err}");
            assert!(!called, "f must not run on a corrupt registry");
            assert_eq!(fs::read_to_string(file(&p)).unwrap(), text);
        }
    }

    #[test]
    fn failing_update_writes_nothing() {
        let dir = scratch("vibe", "reg-fail");
        let p = paths(&dir);
        let err = update(&p, |r| {
            r.workspaces.push(entry("one"));
            Err::<(), _>("nope".to_string())
        })
        .unwrap_err();
        assert_eq!(err, "nope");
        assert!(!file(&p).exists());
        assert!(!lock_file(&p).exists(), "lock released");
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_registry_is_refused() {
        let dir = scratch("vibe", "reg-symlink");
        let p = paths(&dir);
        fs::create_dir_all(&p.store).unwrap();
        fs::write(dir.join("real.json"), r#"{"v":1,"workspaces":[]}"#).unwrap();
        std::os::unix::fs::symlink(dir.join("real.json"), file(&p)).unwrap();
        assert!(load(&p).unwrap_err().contains("not a regular file"));
    }
}
