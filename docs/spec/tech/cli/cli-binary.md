---
type: tech
applies:
  - "crates/vibe/**"
  - "vibe/**"
updated: 2026-11-29
---

# The vibe binary

`crates/vibe`, bin `vibe`, embeds the `vibe-spec` and `vibe-flow` libraries. Both edges
are enforced by the workspace graph test (`check_graph` allows exactly them; [D54](../../decisions/d54-task-workspaces-and-the-full-vibe-cli.md)).
The tool crates never link each other, and spec vocabulary stays out of
`vibe-core`. [D52](../../decisions/d52-one-product-four-concerns.md) makes embedding
the remaining concerns the intended direction; each new edge needs the graph test
amended in the same change.

## Implemented source surface

`vibe config` exposes exactly seven operations: `init`, `import-mcp`, `status`,
`sync`, `install`, `uninstall`, `doctor`. Their flags and handlers are preserved;
see [Global store and projection](cli-store.md). Top-level commands are
`config`, `hook`, `spec`, `flow`, `task` and generated `help`. Bare `vibe config` shows usage
and exits 2 without effects. Old `store`, `sync`, `install`, `uninstall` and
`doctor` commands are removed without aliases; they exit 2 before effects.
`config store` and `config hook` do not exist.

Embedded `vibe spec`
needs no peer or Node; `VIBE_SPEC_BIN` is deprecated and ignored. Raw spec arguments preserve OS strings and `--`. Compatibility
`vibe-spec` remains available for installed skills/hooks. Central source delivery
does not change release/installer distribution.

The front door owns SessionStart projection only, one entry per harness merged
by `vibe config install` (D48). It registers no plugin hook. Spec, flow and instruct
retain their own hook ownership (D25).

## Task workspaces and the planned surface

`vibe task start|list|status|remove|archive` and `vibe flow ...` (a raw
passthrough to `vibe_flow::cli::run`, beside `vibe spec ...`) are implemented:
see [task workspaces](cli-worktree.md) (C2, C3, C6; D54). C1 general dispatch,
C4 and C5 remain NOT STARTED. Approved spec-projects-mcp is a spec-only C1/F22
carve-out. See [Projects and MCP](../spec/spec-projects-mcp.md) and
[global spec space](cli-space.md).
Independent tool installation and release trains are current behavior that
[D52](../../decisions/d52-one-product-four-concerns.md) retires; moving the
installer to the central `vibe` is release/install work.
