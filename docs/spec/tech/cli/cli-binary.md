---
type: tech
applies:
  - "crates/vibe/**"
  - "vibe/**"
updated: 2026-11-29
---

# The vibe binary

`crates/vibe`, bin `vibe`, embeds the shared `vibe-spec` library. This sole
approved tool-crate dependency does not permit other peer imports or spec
vocabulary in `vibe-core`.

## Implemented source surface

Store, projection, sync, hook registration, install, uninstall, `store status`
and doctor
are described in [Global store and projection](cli-store.md). Embedded `vibe spec`
needs no peer or Node; `VIBE_SPEC_BIN` is deprecated and ignored. Compatibility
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

## Planned C1–C6 surface

C1–C6 remain NOT STARTED. Approved spec-projects-mcp is a spec-only C1/F22
carve-out; it does not deliver general dispatch, Spaces or worktree lifecycle.
See [Projects and MCP](../spec/spec-projects-mcp.md),
[worktree lifecycle](cli-worktree.md) and [global spec space](cli-space.md).
Independent tool installation/release trains remain; making the installer
default to central `vibe` remains release/install work.
