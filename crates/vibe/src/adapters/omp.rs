//! OMP: the store's instructions in `~/.omp/agent/AGENTS.md`, its MCP servers in
//! `~/.omp/agent/mcp.json`, and the shared skills hub. The vibe plugin (hooks, skills) is
//! installed through `omp plugin`, see [`super::plugin`].
use super::Ctx;
use super::factory::{self, JsonHost};
use crate::paths::Harness;
use crate::plan::Projection;
use crate::translate::omp as translate_omp;

const MCP_KEY: &str = "omp:mcp";
const INSTRUCTIONS_KEY: &str = "omp:instructions";

fn host<'a>(ctx: &'a Ctx) -> JsonHost<'a> {
    JsonHost {
        dir: &ctx.paths.omp_dir,
        mcp_key: MCP_KEY,
        instructions_key: INSTRUCTIONS_KEY,
        translate: translate_omp,
    }
}

/// Plans the instructions block and the owned keys of `mcp.json`.
pub fn project(ctx: &Ctx, h: Harness) -> Projection {
    let host = host(ctx);
    let mut p = factory::instructions(ctx, h, &host);
    p.merge(factory::mcp(ctx, h, &host));
    p
}

/// Plans the removal of the instructions block, the owned MCP keys and the plugin; files vibe
/// created that end up empty are removed.
pub fn plan_uninstall(ctx: &Ctx, h: Harness) -> Projection {
    let host = host(ctx);
    let mut p = factory::uninstall_instructions(ctx, h, &host);
    p.merge(factory::uninstall_mcp(ctx, h, &host));
    p.merge(super::plugin::plan_uninstall(ctx, h));
    p
}

/// `None` means the original registration is absent or replaced; otherwise the boolean says whether
/// no unowned plugin in any registered scope uses it. Unknown host state is never removed.
pub(crate) fn official_marketplace_exclusive(
    ctx: &Ctx,
    owned: &[String],
) -> Result<Option<bool>, String> {
    use std::path::Path;
    use vibe_core::json::{self, Value};

    fn read(path: &Path) -> Result<Option<Value>, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => json::parse(&text).map(Some).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
    fn used(doc: &Value, ignored: &[String]) -> Result<bool, String> {
        let plugins = doc
            .path(&["plugins"])
            .and_then(Value::as_object)
            .ok_or("invalid OMP plugin registry")?;
        if plugins
            .iter()
            .any(|(_, entries)| entries.as_array().is_none())
        {
            return Err("invalid OMP plugin registry entries".into());
        }
        Ok(plugins.keys().any(|id| {
            id.ends_with("@claude-plugins-official") && !ignored.iter().any(|item| item == id)
        }))
    }
    let root = ctx.paths.home.join(".omp");
    let registry =
        read(&root.join("marketplaces.json"))?.ok_or("OMP marketplace registry missing")?;
    let marketplaces = registry
        .path(&["marketplaces"])
        .and_then(Value::as_array)
        .ok_or("invalid OMP marketplace registry")?;
    if marketplaces.iter().any(|entry| {
        entry.path(&["name"]).and_then(Value::as_str).is_none()
            || entry.path(&["sourceUri"]).and_then(Value::as_str).is_none()
    }) {
        return Err("invalid OMP marketplace entry".into());
    }
    let matches: Vec<_> = marketplaces
        .iter()
        .filter(|v| {
            v.path(&["name"]).and_then(Value::as_str) == Some(super::marketplace::MARKETPLACE)
        })
        .collect();
    if matches.is_empty() {
        return Ok(None);
    }
    if matches.len() != 1 {
        return Err("duplicate OMP official marketplace registrations".into());
    }
    if matches[0].path(&["sourceUri"]).and_then(Value::as_str)
        != Some("https://github.com/anthropics/claude-plugins-official.git")
    {
        return Ok(None);
    }
    if let Some(global) = read(&root.join("plugins/installed_plugins.json"))?
        && used(&global, owned)?
    {
        return Ok(Some(false));
    }
    if let Some(projects) = read(&root.join("plugins/project_registries.json"))? {
        let registries = projects
            .path(&["registries"])
            .and_then(Value::as_array)
            .ok_or("invalid OMP project registry list")?;
        for entry in registries {
            let path = entry.as_str().ok_or("invalid OMP project registry path")?;
            if !Path::new(path).is_absolute() {
                return Err("relative OMP project registry path".into());
            }
            let project =
                read(Path::new(path))?.ok_or("registered OMP project registry missing")?;
            if used(&project, &[])? {
                return Ok(Some(false));
            }
        }
    }
    Ok(Some(true))
}
