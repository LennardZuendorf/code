---
type: area
code:
  - "flow/content"
updated: 2026-11-29
---

# The Steering concern (instruct)

## Product piece

| Piece | What It Owns | Lives In |
|---|---|---|
| `instruct` | Instruction tiers, blocks, channels, budgets, providers, sync | `instruct/` |

Planned: the `instruct/` directory does not exist yet. The code ships today in `flow/content` (policy, defaults, blocks), which is this area's `code:` path.

## Features

| Concern | Covers | Lives in |
|---|---|---|
| **instruct** | Layered, budgeted instruction injection: tiers, blocks, channels, providers, sync. | `instruct/` |

## Feature boundaries

| Concern | Owns | Does not own | Reads from | Writes for |
|---|---|---|---|---|
| instruct | Tiers, blocks, channels, budgets, lints, providers, sources/sync, managed-block composition, `SessionStart`/`UserPromptSubmit` | Any provider's content, the cursor, spec docs | `.vibe/run/inject/*.json`, `.vibe/providers/*.json` | Nothing |
