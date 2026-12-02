---
type: concept
updated: 2026-11-29
---

# The vibe CLI (v0.5)

Current source delivers shared configuration through `vibe config`, the stable
`vibe hook session-start` runtime entry and embedded `vibe spec` and `vibe flow`, and `vibe task start|list|status|remove|archive` ([D54](../../../decisions/d54-task-workspaces-and-the-full-vibe-cli.md)).
See [configuration tool](../areas/config-tool.md) and [binary contract](../../../tech/cli/cli-binary.md).
The remaining C1, C4 and C5 capabilities below remain targets.

## Product piece

| Piece | What It Owns | Lives In |
|---|---|---|
| `vibe` CLI (v0.5) | Front door: tool dispatch, task lifecycle, global spec space, global blocks | `crates/vibe`, plugin `vibe/` |

## Features

| Tool | Covers | Lives in |
|---|---|---|
| **vibe CLI** (v0.5) | Front door + cross-tool capabilities: task lifecycle, global lessons, cross-repo visibility, global blocks. | `crates/vibe`, plugin `vibe/` |
