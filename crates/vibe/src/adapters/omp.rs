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
