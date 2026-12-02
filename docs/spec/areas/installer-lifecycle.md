---
type: area
code:
  - "crates/vibe/src/cmd/uninstall.rs"
  - "crates/vibe/src/cmd/doctor.rs"
  - "crates/vibe/src/localstate.rs"
  - "crates/vibe/src/legacy.rs"
updated: 2026-11-29
---

# Installer lifecycle

Part of [Installer](installer.md).

## Records and uninstall

- Global `state.json`: plugin actions (key `<host>` or `<host>@<repo>`), links, MCP,
  projection hashes. The store `~/.config/vibe` survives uninstall.
- `<repo>/.vibe/install-state.json`: pointer records `plugin`, `file`, `config` (actions
  live in global state), `block`, `lines`, `cursor`.
- `vibe uninstall` reverses recorded actions only. A pointer with no global record exits 1
  with a recovery hint (remove by hand, delete the record file). A missing host CLI drops
  the record with a Note, exit 0. Codex `--local` uninstall keeps the user plugin; the
  cursor is reported, never removed. A user-owned `vibe.ts` is never overwritten.

## Migration

`vibe install --local` on a repo with `.vibe/install-manifest.json` removes exactly the
actions it lists (`.claude/hooks/*`, `settings.json` merges) and the manifest; copied
`.agents/skills/*` stay. No manifest, nothing touched. Spec root and cursor are never touched.

## Embedded flow data

The binary embeds the flow machine, policy and skill content. Repo `.agents/flow` data
wins when present; a repo with only a cursor runs from the embedded copy, guard and
Stop gate in-process.

## Doctor

`vibe doctor [hosts] [--local [DIR]] [--json]` checks plugin, hooks, hook binary
version and store projection per host. Capability gaps are named findings; see [known guard gaps](../tech/cli/cli-binary.md).
