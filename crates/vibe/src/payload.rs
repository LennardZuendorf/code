//! The plugin payloads the binary embeds, and the local marketplace `vibe install` lays down.
//!
//! [`materialize`] writes `<data>/plugins/<version>/`:
//!
//! ```text
//! .claude-plugin/marketplace.json   .agents/plugins/marketplace.json   .factory-plugin/marketplace.json
//! claude/  .claude-plugin/plugin.json   skills/ commands/ agents/ hooks/hooks.json
//! codex/   .codex-plugin/plugin.json    skills/                      (hooks inline in the manifest)
//! droid/   .factory-plugin/plugin.json  skills/ commands/ hooks/hooks.json
//! .omp-plugin/marketplace.json
//! omp/     package.json  vibe.ts  skills/                (an OMP extension package)
//! opencode/vibe.ts
//! ```
//!
//! Each agent installs its own tree. The trees differ because the hook command carries
//! `--host <id>`, so one shared `hooks.json` cannot serve two agents. The skills are real
//! files in every tree: Codex and Droid drop symlinked skill directories (vibe#71).
//! Every host's tree is rendered from the same templates in `payload/`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::hooks_json::unquotable;
use crate::paths::{Harness, Paths};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

/// The hooks the Claude-format hosts register: host event name and the `vibe hook` event
/// name (`Kind::id`). `payload/claude-format/hooks/hooks.json.tmpl` carries the matchers; a
/// test pins the two together.
const CLAUDE_FORMAT_EVENTS: &[(&str, &str)] = &[
    ("SessionStart", "session-start"),
    ("UserPromptSubmit", "prompt"),
    ("PreToolUse", "pre-tool"),
    ("PostToolUse", "post-tool"),
    ("Stop", "stop"),
];

/// The hook events `host` registers through a `hooks.json`-shaped file or manifest, as
/// `(host event name, vibe hook event name)`.
///
/// Claude, Codex and Droid share one vocabulary. OpenCode and OMP wire events in their TS
/// shims, and Hermes wires shell hooks in its config; none has a hooks file, so each is empty.
pub fn hook_events(host: Harness) -> &'static [(&'static str, &'static str)] {
    match host {
        Harness::Claude | Harness::Codex | Harness::Droid => CLAUDE_FORMAT_EVENTS,
        Harness::Opencode | Harness::Omp | Harness::Hermes => &[],
    }
}

/// Every embedded file's path: `payload/…` templates and `skills/<name>/…` trees.
pub fn embedded_paths() -> Vec<&'static str> {
    embedded::EMBEDDED.iter().map(|(p, _, _)| *p).collect()
}

/// A file of an embedded skill, by path relative to the embedded `skills/` tree
/// (`flow/state-machine.json`).
fn skill_asset(rel: &str) -> Option<&'static [u8]> {
    asset(&format!("skills/{rel}")).ok()
}

/// The spec skill shipped in this binary.
pub fn embedded_spec_skill() -> Option<&'static str> {
    std::str::from_utf8(skill_asset("spec/SKILL.md")?).ok()
}

/// The flow data the binary embeds, for a repository that carries none of its own.
pub fn flow_embedding() -> vibe_flow::paths::Embedded {
    vibe_flow::paths::Embedded(skill_asset)
}

/// One file of the marketplace: path under the version directory, bytes, executable.
type Out = (String, Vec<u8>, bool);

fn asset(path: &str) -> Result<&'static [u8], String> {
    embedded::EMBEDDED
        .iter()
        .find(|(p, _, _)| *p == path)
        .map(|(_, bytes, _)| *bytes)
        .ok_or_else(|| format!("embedded payload {path} is missing"))
}

fn asset_text(path: &str) -> Result<&'static str, String> {
    std::str::from_utf8(asset(path)?).map_err(|e| format!("embedded payload {path}: {e}"))
}

/// Escapes `s` for the inside of a JSON (or JS) double-quoted string.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// The `(PreToolUse, PostToolUse)` matchers of `host`.
///
/// Claude and Codex share Claude's tool names: Codex matches `apply_patch` through its `Edit`
/// and `Write` aliases and shell calls as `Bash` (checked with `codex app-server`
/// `hooks/list`). Droid reports its own names, `Execute` and `Create`, and does not alias
/// `ApplyPatch` to `Edit`, so its matchers name them (Droid accepts only names it knows, and
/// has no `MultiEdit` or `NotebookEdit`).
fn matchers(host: &str) -> (&'static str, &'static str) {
    if host == "droid" {
        ("Edit|Create|ApplyPatch|Execute", "Edit|Create|ApplyPatch")
    } else {
        (
            "Edit|Write|MultiEdit|NotebookEdit|Bash",
            if host == "claude" {
                "Edit|Write|MultiEdit|Agent|Task"
            } else {
                "Edit|Write|MultiEdit"
            },
        )
    }
}

/// Substitutes `{{vibe}}`, `{{version}}`, `{{host}}` and the host's tool matchers
/// (`{{pre_matcher}}`, `{{post_matcher}}`); any other `{{` left over is an error.
fn render(
    path: &str,
    template: &str,
    vibe: &str,
    version: &str,
    host: &str,
) -> Result<String, String> {
    let (pre, post) = matchers(host);
    let text = template
        .replace("{{pre_matcher}}", pre)
        .replace("{{post_matcher}}", post)
        .replace("{{vibe}}", &escape(vibe))
        .replace("{{version}}", &escape(version))
        .replace("{{host}}", &escape(host));
    match text.find("{{") {
        Some(at) => Err(format!(
            "payload {path}: unknown placeholder near {:?}",
            text[at..].chars().take(16).collect::<String>()
        )),
        None => Ok(text),
    }
}

/// A version is one path component: it names a directory under the plugins directory.
fn check_version(version: &str) -> Result<(), String> {
    let ok = version
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_'))
        && version
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric());
    if ok {
        Ok(())
    } else {
        Err(format!("{version:?}: not a usable plugin version"))
    }
}

/// The binary path is written into JSON and quoted into shell commands: it must be absolute
/// and free of the characters a double-quoted shell word cannot hold.
fn check_bin(vibe_bin: &Path) -> Result<&str, String> {
    let bin = vibe_bin
        .to_str()
        .ok_or_else(|| format!("{}: path is not UTF-8", vibe_bin.display()))?;
    if !vibe_bin.is_absolute() {
        return Err(format!("{bin}: the vibe binary path must be absolute"));
    }
    if let Some(c) = bin.chars().find(|c| unquotable(*c)) {
        return Err(format!(
            "{bin}: path contains {} and cannot be quoted safely",
            c.escape_debug()
        ));
    }
    Ok(bin)
}

/// The Claude-format manifest template carries every common key. Codex alone adds its hooks,
/// inline, to the same text; Claude and Droid load `hooks/hooks.json` from the tree.
fn with_inline_hooks(manifest: &str, hooks: &str) -> Result<String, String> {
    let body = manifest.trim_end();
    let body = body
        .strip_suffix('}')
        .ok_or_else(|| "manifest template does not end in `}`".to_string())?
        .trim_end();
    let indented = hooks.trim_end().lines().collect::<Vec<_>>().join("\n  ");
    Ok(format!("{body},\n  \"hooks\": {indented}\n}}\n"))
}

fn skill_files(host: &str, out: &mut Vec<Out>) {
    for (path, bytes, exec) in embedded::EMBEDDED {
        if path.starts_with("skills/") {
            out.push((format!("{host}/{path}"), bytes.to_vec(), *exec));
        }
    }
}

/// The TS shim of `host` (`opencode` or `omp`) with the binary path, version and host id
/// rendered in. The OpenCode plugin file is this text laid down at its plugin path.
pub fn shim_text(host: &str, vibe_bin: &Path, version: &str) -> Result<String, String> {
    check_version(version)?;
    let bin = check_bin(vibe_bin)?;
    let src = format!("payload/{host}/vibe.ts");
    render(&src, asset_text(&src)?, bin, version, host)
}

fn build(vibe_bin: &Path, version: &str) -> Result<Vec<Out>, String> {
    check_version(version)?;
    let bin = check_bin(vibe_bin)?;
    let mut out: Vec<Out> = Vec::new();
    let text = |out: &mut Vec<Out>, rel: &str, body: String| {
        out.push((rel.to_string(), body.into_bytes(), false))
    };

    let manifest_src = "payload/claude-format/.claude-plugin/plugin.json";
    let hooks_src = "payload/claude-format/hooks/hooks.json.tmpl";
    let flow_cmd = asset("payload/claude-format/commands/flow.md")?;

    for host in [Harness::Claude, Harness::Codex, Harness::Droid] {
        let id = host.id();
        let manifest = render(manifest_src, asset_text(manifest_src)?, bin, version, id)?;
        let hooks = render(hooks_src, asset_text(hooks_src)?, bin, version, id)?;
        skill_files(id, &mut out);
        match host {
            Harness::Codex => {
                let manifest = with_inline_hooks(&manifest, &hooks)?;
                text(&mut out, "codex/.codex-plugin/plugin.json", manifest);
            }
            Harness::Droid => {
                text(&mut out, "droid/.factory-plugin/plugin.json", manifest);
                text(&mut out, "droid/hooks/hooks.json", hooks);
                out.push(("droid/commands/flow.md".into(), flow_cmd.to_vec(), false));
            }
            _ => {
                text(&mut out, "claude/.claude-plugin/plugin.json", manifest);
                text(&mut out, "claude/hooks/hooks.json", hooks);
                out.push(("claude/commands/flow.md".into(), flow_cmd.to_vec(), false));
                for (path, bytes, exec) in embedded::EMBEDDED {
                    if let Some(agent) = path.strip_prefix("skills/spec/agents/") {
                        out.push((format!("claude/agents/{agent}"), bytes.to_vec(), *exec));
                    }
                }
            }
        }
    }

    for (src, dest) in [
        (
            "payload/marketplace/claude.json",
            ".claude-plugin/marketplace.json",
        ),
        (
            "payload/marketplace/codex.json",
            ".agents/plugins/marketplace.json",
        ),
        (
            "payload/marketplace/droid.json",
            ".factory-plugin/marketplace.json",
        ),
    ] {
        text(
            &mut out,
            dest,
            render(src, asset_text(src)?, bin, version, "")?,
        );
    }
    for shim in ["opencode", "omp"] {
        text(
            &mut out,
            &format!("{shim}/vibe.ts"),
            shim_text(shim, vibe_bin, version)?,
        );
    }
    // OMP prefers `.omp-plugin/marketplace.json` over the Claude-format catalog, and loads
    // the extension a plugin declares in `package.json` (`omp.extensions`).
    let omp_catalog = "payload/marketplace/omp.json";
    text(
        &mut out,
        ".omp-plugin/marketplace.json",
        render(omp_catalog, asset_text(omp_catalog)?, bin, version, "")?,
    );
    let omp_package = "payload/omp/package.json";
    text(
        &mut out,
        "omp/package.json",
        render(omp_package, asset_text(omp_package)?, bin, version, "omp")?,
    );
    skill_files("omp", &mut out);

    out.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some(pair) = out.windows(2).find(|w| w[0].0 == w[1].0) {
        return Err(format!("payload lays {} down twice", pair[0].0));
    }
    Ok(out)
}

/// Writes the local marketplace for `version` under `paths.plugins_dir()` and returns its
/// directory. Every hook command names `vibe_bin`. A re-run rewrites only what differs and
/// prunes anything an older build left behind, so the tree is byte-identical to a fresh one.
/// Other versions' directories are never touched.
pub fn materialize(paths: &Paths, vibe_bin: &Path, version: &str) -> Result<PathBuf, String> {
    materialize_with_hub(paths, vibe_bin, version, None)
}

/// Reconcile OMP after hub projection has completed. Only suppress a bundled skill
/// when the hub actually exposes that name, so a failed link never loses the skill.
pub fn materialize_with_hub(
    paths: &Paths,
    vibe_bin: &Path,
    version: &str,
    state: Option<&crate::state::State>,
) -> Result<PathBuf, String> {
    let mut files = build(vibe_bin, version)?;
    if let Some(state) = state {
        files.retain(|(rel, _, _)| {
            let Some(rest) = rel.strip_prefix("omp/skills/") else {
                return true;
            };
            let Some((name, _)) = rest.split_once('/') else {
                return true;
            };
            let link = paths.agents_skills.join(name);
            let ours = fs::read_link(&link).ok().is_some_and(|target| {
                state.owned.links.iter().any(|(path, recorded)| {
                    Path::new(path) == link && Path::new(recorded) == target
                })
            });
            let prefix = format!("skills/{name}/");
            let identical = embedded::EMBEDDED
                .iter()
                .filter_map(|(path, bytes, _)| path.strip_prefix(&prefix).map(|tail| (tail, bytes)))
                .all(|(tail, bytes)| {
                    fs::read(link.join(tail)).is_ok_and(|actual| actual == *bytes)
                });
            !(ours && identical)
        });
    }
    let base = paths.plugins_dir().join(version);
    fs::create_dir_all(&base).map_err(|e| format!("{}: {e}", base.display()))?;

    let mut keep: BTreeSet<PathBuf> = BTreeSet::new();
    for (rel, bytes, exec) in &files {
        let dest = base.join(rel);
        let mut dir = dest.parent();
        while let Some(d) = dir.filter(|d| *d != base) {
            keep.insert(d.to_path_buf());
            dir = d.parent();
        }
        if let Some(parent) = dest.parent() {
            ensure_dir(&base, parent)?;
        }
        write_file(&dest, bytes, *exec)?;
        keep.insert(dest);
    }
    prune(&base, &keep)?;
    Ok(base)
}

/// Makes `dir` (under `base`) a real directory, replacing a file or link in the way.
fn ensure_dir(base: &Path, dir: &Path) -> Result<(), String> {
    let rel = dir.strip_prefix(base).map_err(|e| e.to_string())?;
    let mut cur = base.to_path_buf();
    for part in rel.components() {
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => {
                fs::remove_file(&cur).map_err(|e| format!("{}: {e}", cur.display()))?;
                fs::create_dir(&cur).map_err(|e| format!("{}: {e}", cur.display()))?;
            }
            Err(_) => fs::create_dir(&cur).map_err(|e| format!("{}: {e}", cur.display()))?,
        }
    }
    Ok(())
}

fn mode(exec: bool) -> u32 {
    if exec { 0o755 } else { 0o644 }
}

#[cfg(unix)]
fn current_mode(meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o777
}

#[cfg(not(unix))]
fn current_mode(_meta: &fs::Metadata) -> u32 {
    0o644
}

#[cfg(unix)]
fn set_mode(path: &Path, exec: bool) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode(exec)))
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _exec: bool) -> Result<(), String> {
    Ok(())
}

/// Writes one file: untouched when it already matches, replaced (never followed) otherwise.
fn write_file(dest: &Path, bytes: &[u8], exec: bool) -> Result<(), String> {
    let err = |e: std::io::Error| format!("{}: {e}", dest.display());
    match fs::symlink_metadata(dest) {
        Ok(m) if m.is_file() => {
            let same = current_mode(&m) == mode(exec)
                && fs::read(dest).is_ok_and(|current| current == bytes);
            if same {
                return Ok(());
            }
        }
        Ok(m) if m.is_dir() => fs::remove_dir_all(dest).map_err(err)?,
        Ok(_) => fs::remove_file(dest).map_err(err)?,
        Err(_) => {}
    }
    let tmp = dest.with_file_name(format!(
        ".{}.vibe-tmp",
        dest.file_name().and_then(|n| n.to_str()).unwrap_or("file")
    ));
    let _ = fs::remove_file(&tmp);
    fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let done = set_mode(&tmp, exec).and_then(|()| fs::rename(&tmp, dest).map_err(err));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// Reconcile the shared OMP package before a host snapshots it.
pub fn reconcile_omp(
    paths: &Paths,
    bin: &Path,
    version: &str,
    state: &crate::state::State,
    fresh: bool,
) -> Result<Option<String>, String> {
    let records: Vec<_> = state
        .owned
        .plugin_actions
        .iter()
        .filter(|(key, action)| {
            (*key == "omp" || key.starts_with("omp@"))
                && action.installed
                && action.version == version
                && Path::new(&action.marketplace_dir) == paths.plugins_dir().join(version)
        })
        .collect();
    if !fresh && records.is_empty() {
        return Ok(None);
    }
    materialize_with_hub(paths, bin, version, Some(state))?;
    let hash = omp_fingerprint(paths, version);
    for (key, action) in records {
        let stamp = format!("omp:payload:{key}");
        if state.targets.get(&stamp) == Some(&hash) {
            continue;
        }
        let mut cmd = std::process::Command::new("omp");
        cmd.args(["plugin", "install", &action.plugin, "--scope"]);
        if let Some(repo) = action.scope.strip_prefix("project:") {
            if !Path::new(repo).is_dir() {
                continue;
            }
            cmd.arg("project").current_dir(repo);
        } else {
            cmd.arg("user");
        }
        let result = cmd
            .arg("--force")
            .output()
            .map_err(|e| format!("omp refresh: {e}"))?;
        if !result.status.success() {
            return Err(format!(
                "omp refresh {}: {}",
                action.plugin,
                String::from_utf8_lossy(&result.stderr).trim()
            ));
        }
    }
    Ok(Some(hash))
}

/// Record the effective package for each installed scope after successful host work.
pub fn stamp_omp(state: &mut crate::state::State, version: &str, hash: &str) -> bool {
    let keys: Vec<String> = state
        .owned
        .plugin_actions
        .iter()
        .filter(|(key, action)| {
            (*key == "omp" || key.starts_with("omp@"))
                && action.installed
                && action.version == version
                && action
                    .scope
                    .strip_prefix("project:")
                    .is_none_or(|repo| Path::new(repo).is_dir())
        })
        .map(|(key, _)| format!("omp:payload:{key}"))
        .collect();
    let mut changed = false;
    for key in keys {
        if state.targets.get(&key).map(String::as_str) != Some(hash) {
            state.targets.insert(key, hash.to_string());
            changed = true;
        }
    }
    changed
}

/// Reports unavailable historical scopes without treating unrelated work as failed.
pub fn missing_omp_scopes(state: &crate::state::State) -> Vec<String> {
    state
        .owned
        .plugin_actions
        .iter()
        .filter_map(|(key, action)| {
            if !(key == "omp" || key.starts_with("omp@")) || !action.installed {
                return None;
            }
            let repo = action.scope.strip_prefix("project:")?;
            (!Path::new(repo).is_dir())
                .then(|| format!("omp refresh pending: project {repo} is missing"))
        })
        .collect()
}

/// Fingerprint OMP's packaged skills and shim, excluding legacy runtime files.
pub fn omp_fingerprint(paths: &Paths, version: &str) -> String {
    let base = paths.plugins_dir().join(version).join("omp");
    let mut bytes = Vec::new();
    for (path, _, _) in embedded::EMBEDDED {
        if let Some(rel) = path.strip_prefix("skills/") {
            bytes.extend_from_slice(path.as_bytes());
            if let Ok(body) = fs::read(base.join("skills").join(rel)) {
                bytes.extend_from_slice(&(body.len() as u64).to_le_bytes());
                bytes.extend_from_slice(&body);
            }
        }
    }
    for rel in ["vibe.ts", "package.json"] {
        if let Ok(body) = fs::read(base.join(rel)) {
            bytes.extend_from_slice(&body);
        }
    }
    vibe_core::markers::hash_bytes(&bytes)
}

/// Removes everything under `dir` that `keep` does not name. Links are removed, not followed.
fn prune(dir: &Path, keep: &BTreeSet<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        // Old packages placed the flow skill at `vibe`; runtime files there
        // are user data even though the surrounding package is refreshed.
        if path.ends_with("skills/vibe/state.json") || path.ends_with("skills/vibe/evidence") {
            continue;
        }
        if keep.contains(&path) {
            if meta.is_dir() {
                prune(&path, keep)?;
            }
        } else if meta.is_dir() {
            prune(&path, keep)?;
            if fs::read_dir(&path)
                .map_err(|e| format!("{}: {e}", path.display()))?
                .next()
                .is_none()
            {
                fs::remove_dir(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            }
        } else {
            fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn render_substitutes_and_refuses_leftovers() {
        let out = render(
            "t",
            "{{vibe}}|{{version}}|{{host}}",
            "/a\"b",
            "1.0",
            "codex",
        )
        .unwrap();
        assert_eq!(out, "/a\\\"b|1.0|codex");
        assert!(render("t", "{{nope}}", "/a", "1", "x").is_err());
    }

    #[test]
    fn inline_hooks_splice_keeps_the_manifest_valid() {
        let merged =
            with_inline_hooks("{\n  \"name\": \"v\"\n}\n", "{\n  \"hooks\": {}\n}\n").unwrap();
        let doc: serde_json::Value = serde_json::from_str(&merged).unwrap();
        assert_eq!(doc["name"], "v");
        assert!(doc["hooks"]["hooks"].is_object());
    }

    #[test]
    fn the_hooks_template_and_hook_events_agree() {
        let tmpl = asset_text("payload/claude-format/hooks/hooks.json.tmpl").unwrap();
        let rendered = render("t", tmpl, "/v", "1", "claude").unwrap();
        let doc: serde_json::Value = serde_json::from_str(&rendered).unwrap();
        let hooks = doc["hooks"].as_object().unwrap();
        let events: Vec<&str> = hooks.keys().map(String::as_str).collect();
        let mut want: Vec<&str> = CLAUDE_FORMAT_EVENTS.iter().map(|(e, _)| *e).collect();
        let mut got = events;
        want.sort_unstable();
        got.sort_unstable();
        assert_eq!(got, want);
        for (event, kind) in CLAUDE_FORMAT_EVENTS {
            let command = hooks[*event][0]["hooks"][0]["command"].as_str().unwrap();
            assert_eq!(command, format!("\"/v\" hook {kind} --host claude"));
        }
    }
}
