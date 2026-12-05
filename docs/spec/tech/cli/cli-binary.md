---
type: tech
applies:
  - "crates/vibe/**"
  - "vibe/**"
updated: 2026-12-04
---

# The vibe binary

`crates/vibe`, bin `vibe`, embeds the shared `vibe-spec` and `vibe-flow` libraries.
These are the only tool-crate edges, enforced by the workspace graph test (`check_graph` allows exactly them; [D54](../../decisions/d54-task-workspaces-and-the-full-vibe-cli.md)), and
concern vocabulary stays out of `vibe-core`. This is the direction of
[D52](../../decisions/d52-one-product-four-concerns.md); `vibe-instruct` joins when it exists.

## Implemented source surface

`vibe config` exposes four store operations: `init`, `import-mcp`, `status`, `sync`;
see [Global store and projection](cli-store.md). Top-level commands are `config`,
`install`, `uninstall`, `doctor`, `hook`, `spec`, `flow`, `task`, `review` and
generated `help`; `config store` and `config hook` do not exist. The installer release
keeps `install`, `uninstall` and `doctor` at the top level (D48 amended); `config
install|uninstall|doctor`, `store` and bare `sync` do not exist and exit 2 before effects.
Bare `vibe config` shows usage and exits 2 without effects.

`vibe review <args>` forwards the whole tail (help and `--` included) to `vibe-flow review`, preferring the sibling binary and relaying its exit code; with neither on `PATH` it exits 1.
Review adds no crate edge: `vibe` already links `vibe-spec` and `vibe-flow`.

Embedded `vibe spec`
needs no peer or Node; `VIBE_SPEC_BIN` is deprecated and ignored. Raw spec arguments preserve OS strings and `--`. Compatibility
`vibe-spec` remains available for installed skills/hooks. Central source delivery
does not change release/installer distribution.

`vibe install` wires six hosts (claude, codex, droid, opencode, hermes, omp) at global
or local scope, and the hooks run through `vibe hook <event> --host <id>`
([installer](../../areas/installer.md), D48 amended). Spec, flow and instruct
retain their own hook ownership (D25).

## Known guard gaps

`vibe doctor` names these; none is faked away.

- Shell writes are warn-only; the guard blocks edit tools.
- Codex and Droid patch-tool coverage rests on an unverified payload field and fails open.
- Codex hooks need one-time trust in `/hooks`.
- OpenCode has no Stop that can force a continue.
- Hermes Stop (`pre_verify`) fires only after edits, and the hook cwd may differ.
- Hermes and OpenCode show guard warnings only through the relay.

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
