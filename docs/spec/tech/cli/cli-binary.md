---
type: tech
applies:
  - "crates/vibe/**"
  - "vibe/**"
updated: 2026-11-29
---

# The vibe binary

`crates/vibe`, bin `vibe`, embeds the `vibe-spec` and `vibe-flow` libraries
(D20 amended by D49; `check_graph` allows exactly these two edges). The tool
crates never link each other, and `vibe-core` takes no peer imports or spec
vocabulary.

## Implemented source surface

Store, projection, sync, hook registration, install, uninstall, `store status`
and doctor
are described in [Global store and projection](cli-store.md). Embedded `vibe spec`
needs no peer or Node; `VIBE_SPEC_BIN` is deprecated and ignored. Compatibility
`vibe-spec` remains available for installed skills/hooks. Central source delivery
does not change release/installer distribution.

The front door owns SessionStart projection only, one entry per harness merged
by `vibe install` (D48). It registers no plugin hook. Spec, flow and instruct
retain their own hook ownership (D25).

## Task workspaces and the planned surface

`vibe task start|list|status|remove|archive` and `vibe flow ...` (a raw
passthrough to `vibe_flow::cli::run`, beside `vibe spec ...`) are implemented:
see [task workspaces](cli-worktree.md) (C2, C3, C6; D49). C1 general dispatch,
C4 and C5 remain NOT STARTED. Approved spec-projects-mcp is a spec-only C1/F22
carve-out. See [Projects and MCP](../spec/spec-projects-mcp.md) and
[global spec space](cli-space.md).
Independent tool installation/release trains remain; making the installer
default to central `vibe` remains release/install work.
