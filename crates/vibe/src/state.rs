//! The projection state: what vibe last wrote and what it owns.
use std::collections::BTreeMap;

use vibe_core::json::{self, Object, Value};

use crate::paths::{Harness, Paths};
use crate::plan::{OwnedEdit, PlanItem};
use crate::store::read_optional;

/// What vibe owns in the harness configs.
#[derive(Clone, Default, PartialEq)]
pub struct Owned {
    /// Claude MCP servers with the canonical JSON vibe added, sorted by name.
    pub mcp_claude: Vec<(String, Value)>,
    /// Owned MCP names per harness id (`codex`, `droid`).
    pub mcp_names: BTreeMap<String, Vec<String>>,
    /// The hook command per harness id.
    pub hooks: BTreeMap<String, String>,
    /// The plugin path per harness id.
    pub plugins: BTreeMap<String, String>,
    /// `(path, target)` of each link vibe made, sorted.
    pub links: Vec<(String, String)>,
    /// Paths vibe created, sorted.
    pub created: Vec<String>,
    /// The plugin installs vibe ran through a host's own plugin CLI, by [`plugin_key`].
    pub plugin_actions: BTreeMap<String, PluginAction>,
    /// Plugins vibe installed from the official marketplace, by harness id, as
    /// `<id>@<marketplace>` sorted. An empty list records a successful marketplace registration
    /// without claiming any plugin or ownership of the marketplace.
    pub extra_plugins: BTreeMap<String, Vec<String>>,
    /// A successful OMP official marketplace registration made by vibe.
    pub omp_official_marketplace: bool,
    /// The settings keys vibe wrote into a host's own settings file, by `<host>:<name>`
    /// (`claude:instructionFiles`). Uninstall removes one only while its value is unchanged.
    pub settings: BTreeMap<String, SettingRecord>,
    /// The managed blocks vibe wrote into files outside any repository, by `<host>:<name>`
    /// (`claude:checkout-parent`).
    pub blocks: BTreeMap<String, BlockRecord>,
}

/// One managed block vibe wrote into a file outside any repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockRecord {
    /// The file holding the block (absolute).
    pub file: String,
    /// The hash of the block body vibe wrote.
    pub hash: String,
    /// True when vibe created the file.
    pub created: bool,
}

/// One key vibe set in a host's settings file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingRecord {
    /// The settings file (absolute).
    pub file: String,
    /// The JSON pointer of the key inside the file.
    pub pointer: String,
    /// The value vibe set.
    pub value: String,
}

/// One plugin install vibe ran through a host's plugin CLI; uninstall and upgrade reverse it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginAction {
    /// The marketplace directory the host was pointed at.
    pub marketplace_dir: String,
    /// The marketplace name the host registered (Droid names it after the directory).
    pub marketplace: String,
    /// The plugin id (`vibe@<marketplace>`).
    pub plugin: String,
    /// The vibe version that laid the marketplace down.
    pub version: String,
    /// The `vibe` binary the plugin's hooks run.
    pub vibe_bin: String,
    /// `user`, or `project:<repository>`.
    pub scope: String,
    /// False while only the marketplace is registered: the install call has not succeeded (yet).
    pub installed: bool,
    /// Where the host registered the marketplace (`user`). Absent in a record an earlier vibe
    /// wrote, where Claude's project install declared the marketplace in the repository.
    pub marketplace_scope: Option<String>,
}

/// The key of a plugin action: the host id, plus `@<repository>` for a project scope.
pub fn plugin_key(host: Harness, project: Option<&std::path::Path>) -> String {
    match project {
        None => host.id().to_string(),
        Some(dir) => format!("{}@{}", host.id(), dir.display()),
    }
}

impl std::fmt::Debug for Owned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let claude: Vec<&str> = self.mcp_claude.iter().map(|(n, _)| n.as_str()).collect();
        f.debug_struct("Owned")
            .field("mcp_claude", &claude)
            .field("mcp_names", &self.mcp_names)
            .field("hooks", &self.hooks)
            .field("plugins", &self.plugins)
            .field("links", &self.links)
            .field("created", &self.created)
            .field("plugin_actions", &self.plugin_actions)
            .field("extra_plugins", &self.extra_plugins)
            .field("omp_official_marketplace", &self.omp_official_marketplace)
            .field("settings", &self.settings)
            .field("blocks", &self.blocks)
            .finish()
    }
}

/// The contents of `state.json`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    /// Store hash of the last fully successful run.
    pub store_hash: String,
    /// Hash of `mcp.json` at the last fully successful run.
    pub mcp_hash: String,
    /// Target key to the hash vibe last wrote there.
    pub targets: BTreeMap<String, String>,
    /// Ownership records.
    pub owned: Owned,
}

fn corrupt(paths: &Paths, why: &str) -> String {
    format!("{}: {why}", paths.state_file().display())
}

fn strings(v: &Value, what: &str) -> Result<Vec<String>, String> {
    let list = v
        .as_array()
        .ok_or_else(|| format!("\"{what}\" must be an array"))?;
    list.iter()
        .map(|s| {
            s.as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("\"{what}\" must hold strings"))
        })
        .collect()
}

fn string_map(v: &Value, what: &str) -> Result<BTreeMap<String, String>, String> {
    let obj = v
        .as_object()
        .ok_or_else(|| format!("\"{what}\" must be an object"))?;
    obj.iter()
        .map(|(k, v)| {
            v.as_str()
                .map(|s| (k.to_string(), s.to_string()))
                .ok_or_else(|| format!("\"{what}\" must hold strings"))
        })
        .collect()
}

fn text(obj: &Object, key: &str) -> Result<String, String> {
    match obj.get(key) {
        None => Ok(String::new()),
        Some(v) => v
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| format!("\"{key}\" must be a string")),
    }
}

fn plugin_actions(v: &Value) -> Result<BTreeMap<String, PluginAction>, String> {
    let obj = v
        .as_object()
        .ok_or("\"owned.plugin_actions\" must be an object")?;
    let mut out = BTreeMap::new();
    for (key, entry) in obj.iter() {
        let get = |k: &str| {
            entry
                .path(&[k])
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("\"owned.plugin_actions\" entries need a \"{k}\" string"))
        };
        out.insert(
            key.to_string(),
            PluginAction {
                marketplace_dir: get("marketplace_dir")?,
                marketplace: get("marketplace")?,
                plugin: get("plugin")?,
                version: get("version")?,
                vibe_bin: get("vibe_bin")?,
                scope: get("scope")?,
                installed: !matches!(entry.path(&["installed"]), Some(Value::Bool(false))),
                marketplace_scope: entry
                    .path(&["marketplace_scope"])
                    .and_then(Value::as_str)
                    .map(str::to_string),
            },
        );
    }
    Ok(out)
}

fn settings(v: &Value) -> Result<BTreeMap<String, SettingRecord>, String> {
    let obj = v
        .as_object()
        .ok_or("\"owned.settings\" must be an object")?;
    let mut out = BTreeMap::new();
    for (key, entry) in obj.iter() {
        let get = |k: &str| {
            entry
                .path(&[k])
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("\"owned.settings\" entries need a \"{k}\" string"))
        };
        out.insert(
            key.to_string(),
            SettingRecord {
                file: get("file")?,
                pointer: get("pointer")?,
                value: get("value")?,
            },
        );
    }
    Ok(out)
}

fn blocks(v: &Value) -> Result<BTreeMap<String, BlockRecord>, String> {
    let obj = v.as_object().ok_or("\"owned.blocks\" must be an object")?;
    let mut out = BTreeMap::new();
    for (key, entry) in obj.iter() {
        let text = |k: &str| {
            entry
                .path(&[k])
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("\"owned.blocks\" entries need a \"{k}\" string"))
        };
        let created = match entry.path(&["created"]) {
            Some(Value::Bool(b)) => *b,
            _ => return Err("\"owned.blocks\" entries need a \"created\" boolean".to_string()),
        };
        out.insert(
            key.to_string(),
            BlockRecord {
                file: text("file")?,
                hash: text("hash")?,
                created,
            },
        );
    }
    Ok(out)
}

fn parse(root: &Value) -> Result<State, String> {
    let obj = root.as_object().ok_or("expected a JSON object")?;
    match obj.get("v") {
        Some(Value::Number(n)) if n.as_str() == "1" => {}
        _ => return Err("unsupported state version".to_string()),
    }
    let mut state = State {
        store_hash: text(obj, "store_hash")?,
        mcp_hash: text(obj, "mcp_hash")?,
        ..State::default()
    };
    if let Some(t) = obj.get("targets") {
        let t = t.as_object().ok_or("\"targets\" must be an object")?;
        for (k, v) in t.iter() {
            let hash = v
                .path(&["hash"])
                .and_then(Value::as_str)
                .ok_or("\"targets\" entries need a \"hash\" string")?;
            state.targets.insert(k.to_string(), hash.to_string());
        }
    }
    let Some(owned) = obj.get("owned") else {
        return Ok(state);
    };
    let owned = owned.as_object().ok_or("\"owned\" must be an object")?;
    if let Some(mcp) = owned.get("mcp") {
        let mcp = mcp.as_object().ok_or("\"owned.mcp\" must be an object")?;
        for (k, v) in mcp.iter() {
            if k == "claude" {
                let servers = v
                    .as_object()
                    .ok_or("\"owned.mcp.claude\" must be an object")?;
                state.owned.mcp_claude = servers
                    .iter()
                    .map(|(n, c)| (n.to_string(), c.clone()))
                    .collect();
            } else {
                state
                    .owned
                    .mcp_names
                    .insert(k.to_string(), strings(v, "owned.mcp")?);
            }
        }
    }
    if let Some(h) = owned.get("hooks") {
        state.owned.hooks = string_map(h, "owned.hooks")?;
    }
    if let Some(p) = owned.get("plugins") {
        state.owned.plugins = string_map(p, "owned.plugins")?;
    }
    if let Some(l) = owned.get("links") {
        let list = l.as_array().ok_or("\"owned.links\" must be an array")?;
        for e in list {
            let get = |k| e.path(&[k]).and_then(Value::as_str);
            let (Some(path), Some(target)) = (get("path"), get("target")) else {
                return Err("\"owned.links\" entries need \"path\" and \"target\" strings".into());
            };
            state
                .owned
                .links
                .push((path.to_string(), target.to_string()));
        }
    }
    if let Some(c) = owned.get("created") {
        state.owned.created = strings(c, "owned.created")?;
    }
    if let Some(a) = owned.get("plugin_actions") {
        state.owned.plugin_actions = plugin_actions(a)?;
    }
    if let Some(x) = owned.get("extra_plugins") {
        let obj = x
            .as_object()
            .ok_or("\"owned.extra_plugins\" must be an object")?;
        for (host, list) in obj.iter() {
            state
                .owned
                .extra_plugins
                .insert(host.to_string(), strings(list, "owned.extra_plugins")?);
        }
    }
    if let Some(v) = owned.get("omp_official_marketplace") {
        state.owned.omp_official_marketplace = v
            .as_bool()
            .ok_or("\"owned.omp_official_marketplace\" must be a boolean")?;
    }
    if let Some(v) = owned.get("settings") {
        state.owned.settings = settings(v)?;
    }
    if let Some(v) = owned.get("blocks") {
        state.owned.blocks = blocks(v)?;
    }
    Ok(state)
}

/// Loads the state. A missing file is the default; invalid JSON, another version or a
/// wrong shape is a refusal line. Unknown fields are ignored.
pub fn load(paths: &Paths) -> Result<State, String> {
    let Some(bytes) = read_optional(&paths.state_file())? else {
        return Ok(State::default());
    };
    let text = String::from_utf8(bytes).map_err(|_| corrupt(paths, "not valid UTF-8"))?;
    let root = json::parse(&text).map_err(|e| corrupt(paths, &e.to_string()))?;
    parse(&root).map_err(|e| corrupt(paths, &e))
}

fn obj(pairs: Vec<(&str, Value)>) -> Value {
    let mut o = Object::new();
    for (k, v) in pairs {
        o.insert(k, v);
    }
    Value::Object(o)
}

fn string_array(list: &[String]) -> Value {
    Value::Array(list.iter().map(|s| Value::str(s)).collect())
}

fn string_object(map: &BTreeMap<String, String>) -> Value {
    obj(map
        .iter()
        .map(|(k, v)| (k.as_str(), Value::str(v)))
        .collect())
}

/// The on-disk JSON form of `state`.
pub fn to_value(state: &State) -> Value {
    let mut mcp = Object::new();
    let mut claude = Object::new();
    for (name, canonical) in &state.owned.mcp_claude {
        claude.insert(name.as_str(), canonical.clone());
    }
    mcp.insert("claude", Value::Object(claude));
    for (id, names) in &state.owned.mcp_names {
        mcp.insert(id.as_str(), string_array(names));
    }
    let links = state
        .owned
        .links
        .iter()
        .map(|(p, t)| obj(vec![("path", Value::str(p)), ("target", Value::str(t))]))
        .collect();
    let targets = obj(state
        .targets
        .iter()
        .map(|(k, h)| (k.as_str(), obj(vec![("hash", Value::str(h))])))
        .collect());
    let mut owned_fields = vec![
        ("mcp", Value::Object(mcp)),
        ("hooks", string_object(&state.owned.hooks)),
        ("plugins", string_object(&state.owned.plugins)),
        ("links", Value::Array(links)),
        ("created", string_array(&state.owned.created)),
    ];
    if !state.owned.plugin_actions.is_empty() {
        let actions = obj(state
            .owned
            .plugin_actions
            .iter()
            .map(|(k, a)| {
                let mut fields = vec![
                    ("marketplace_dir", Value::str(&a.marketplace_dir)),
                    ("marketplace", Value::str(&a.marketplace)),
                    ("plugin", Value::str(&a.plugin)),
                    ("version", Value::str(&a.version)),
                    ("vibe_bin", Value::str(&a.vibe_bin)),
                    ("scope", Value::str(&a.scope)),
                ];
                if let Some(ms) = &a.marketplace_scope {
                    fields.push(("marketplace_scope", Value::str(ms)));
                }
                fields.push(("installed", Value::Bool(a.installed)));
                (k.as_str(), obj(fields))
            })
            .collect());
        owned_fields.push(("plugin_actions", actions));
    }
    if !state.owned.extra_plugins.is_empty() {
        let extras = obj(state
            .owned
            .extra_plugins
            .iter()
            .map(|(h, ids)| (h.as_str(), string_array(ids)))
            .collect());
        owned_fields.push(("extra_plugins", extras));
    }
    if state.owned.omp_official_marketplace {
        owned_fields.push(("omp_official_marketplace", Value::Bool(true)));
    }
    if !state.owned.settings.is_empty() {
        let entries = obj(state
            .owned
            .settings
            .iter()
            .map(|(k, r)| {
                (
                    k.as_str(),
                    obj(vec![
                        ("file", Value::str(&r.file)),
                        ("pointer", Value::str(&r.pointer)),
                        ("value", Value::str(&r.value)),
                    ]),
                )
            })
            .collect());
        owned_fields.push(("settings", entries));
    }
    if !state.owned.blocks.is_empty() {
        let entries = obj(state
            .owned
            .blocks
            .iter()
            .map(|(k, r)| {
                (
                    k.as_str(),
                    obj(vec![
                        ("file", Value::str(&r.file)),
                        ("hash", Value::str(&r.hash)),
                        ("created", Value::Bool(r.created)),
                    ]),
                )
            })
            .collect());
        owned_fields.push(("blocks", entries));
    }
    let owned = obj(owned_fields);
    obj(vec![
        ("v", json::parse("1").unwrap_or(Value::Null)),
        ("store_hash", Value::str(&state.store_hash)),
        ("mcp_hash", Value::str(&state.mcp_hash)),
        ("targets", targets),
        ("owned", owned),
    ])
}

/// The plan item that writes `state` to `state.json`. The harness is a placeholder: the
/// state file belongs to no harness.
pub fn save_plan(paths: &Paths, state: &State) -> PlanItem {
    PlanItem::FileWrite {
        harness: Harness::Claude,
        show: "state.json".to_string(),
        path: paths.state_file(),
        bytes: json::to_pretty(&to_value(state)).into_bytes(),
    }
}

fn insert_sorted<T: Ord>(list: &mut Vec<T>, item: T) {
    if let Err(at) = list.binary_search(&item) {
        list.insert(at, item);
    }
}

impl State {
    /// Applies one edit.
    pub fn apply(&mut self, edit: OwnedEdit) {
        match edit {
            OwnedEdit::McpClaude { name, canonical } => {
                self.owned.mcp_claude.retain(|(n, _)| *n != name);
                if let Some(c) = canonical {
                    let at = self.owned.mcp_claude.partition_point(|(n, _)| *n < name);
                    self.owned.mcp_claude.insert(at, (name, c));
                }
            }
            OwnedEdit::McpNames { harness, names } => {
                if names.is_empty() {
                    self.owned.mcp_names.remove(harness.id());
                } else {
                    self.owned.mcp_names.insert(harness.id().to_string(), names);
                }
            }
            OwnedEdit::Hook { harness, command } => {
                set_or_clear(&mut self.owned.hooks, harness, command)
            }
            OwnedEdit::PluginFile { key, path } => match path {
                Some(p) => {
                    self.owned.plugins.insert(key, p);
                }
                None => {
                    self.owned.plugins.remove(&key);
                }
            },
            OwnedEdit::Link {
                path,
                target,
                present,
            } => {
                self.owned.links.retain(|(p, _)| *p != path);
                if present {
                    insert_sorted(&mut self.owned.links, (path, target));
                }
            }
            OwnedEdit::Created { path } => insert_sorted(&mut self.owned.created, path),
            OwnedEdit::PluginAction { key, action } => match action {
                Some(a) => {
                    self.owned.plugin_actions.insert(key, a);
                }
                None => {
                    self.owned.plugin_actions.remove(&key);
                }
            },
            OwnedEdit::ExtraPlugins { host, plugins } => {
                if !plugins.is_empty() || self.owned.extra_plugins.contains_key(host.id()) {
                    self.owned
                        .extra_plugins
                        .insert(host.id().to_string(), plugins);
                }
            }
            OwnedEdit::ExtraMarketplaceRegistered { host } => {
                self.owned
                    .extra_plugins
                    .entry(host.id().to_string())
                    .or_default();
            }
            OwnedEdit::OmpOfficialMarketplace { owned } => {
                self.owned.omp_official_marketplace = owned;
            }
            OwnedEdit::Setting { key, record } => match record {
                Some(r) => {
                    self.owned.settings.insert(key, r);
                }
                None => {
                    self.owned.settings.remove(&key);
                }
            },
            OwnedEdit::Block { key, record } => match record {
                Some(r) => {
                    self.owned.blocks.insert(key, r);
                }
                None => {
                    self.owned.blocks.remove(&key);
                }
            },
            OwnedEdit::Target { key, hash } => match hash {
                Some(h) => {
                    self.targets.insert(key, h);
                }
                None => {
                    self.targets.remove(&key);
                }
            },
        }
    }
}

/// True when `key` is `host` or `host@<repository>`.
pub fn is_host_key(key: &str, h: Harness) -> bool {
    key == h.id()
        || key
            .strip_prefix(h.id())
            .is_some_and(|rest| rest.starts_with('@'))
}

impl State {
    /// True when something in the state belongs to `h` alone: a plugin install or file, a
    /// hook, owned MCP servers, or a target hash with the host's prefix (`codex:` also covers
    /// the project config blocks). Links, created paths and the cache stamps are shared.
    pub fn host_records(&self, h: Harness) -> bool {
        let id = h.id();
        let o = &self.owned;
        o.plugin_actions.keys().any(|k| is_host_key(k, h))
            || o.settings
                .keys()
                .any(|k| k.strip_prefix(id).is_some_and(|r| r.starts_with(':')))
            || o.blocks
                .keys()
                .any(|k| k.strip_prefix(id).is_some_and(|r| r.starts_with(':')))
            || o.plugins.keys().any(|k| is_host_key(k, h))
            || o.hooks.contains_key(id)
            || (h == Harness::Claude && !o.mcp_claude.is_empty())
            || o.mcp_names.get(id).is_some_and(|n| !n.is_empty())
            || o.extra_plugins.get(id).is_some_and(|l| !l.is_empty())
            || (h == Harness::Omp && o.omp_official_marketplace)
            || self
                .targets
                .keys()
                .any(|k| k.strip_prefix(id).is_some_and(|r| r.starts_with(':')))
    }

    /// How many records the state holds: every owned entry and every target hash.
    pub fn record_count(&self) -> usize {
        let o = &self.owned;
        o.mcp_claude.len()
            + o.mcp_names.values().map(Vec::len).sum::<usize>()
            + o.hooks.len()
            + o.plugins.len()
            + o.links.len()
            + o.created.len()
            + o.plugin_actions.len()
            + o.extra_plugins.values().map(Vec::len).sum::<usize>()
            + usize::from(o.omp_official_marketplace)
            + o.settings.len()
            + o.blocks.len()
            + self.targets.len()
    }
}

fn set_or_clear(map: &mut BTreeMap<String, String>, h: Harness, value: Option<String>) {
    match value {
        Some(v) => {
            map.insert(h.id().to_string(), v);
        }
        None => {
            map.remove(h.id());
        }
    }
}
