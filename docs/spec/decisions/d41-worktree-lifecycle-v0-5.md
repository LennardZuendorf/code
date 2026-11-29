---
type: decision
updated: 2026-11-29
---

- **D41 — Worktree lifecycle (v0.5).** `vibe worktree create/list/remove/archive` provisions git worktrees with isolated runtime state and a bootstrapped harness; the only hard refusal is `remove` on a mid-flow cursor; everything else advises. [D51](d51-the-task-is-the-work-unit.md) renames the surface `vibe task new/list/remove/archive` and keeps this behavior.
