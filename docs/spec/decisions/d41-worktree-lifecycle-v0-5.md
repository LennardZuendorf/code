---
type: decision
updated: 2026-11-29
---

- **D41 — Worktree lifecycle (v0.5).** `vibe worktree create/list/remove/archive` provisions git worktrees with isolated runtime state and a bootstrapped harness; the only hard refusal is `remove` on a mid-flow cursor; everything else advises. [D51](d51-the-task-is-the-work-unit.md) renames the surface `vibe task new/list/remove/archive` and keeps this behavior.

- **Amended 2026-11-29 (D54).** The shipped verbs are `vibe task start|list|status|remove|archive`; the internal concept is the *task workspace* (module `workspace`, registry `<store>/workspaces.json`). A workspace holds one worktree per repository on a shared branch, so `create` and D51's `new` became `start`. Dirty and git-ignored worktrees only warn: every path is named before removal. The hard refusals are a mid-flow cursor (or an unreadable one) and an entry or folder that is not what `start` made. `archive` moves uncommitted spec residue to the main checkout, then removes. See [D54](d54-task-workspaces-and-the-full-vibe-cli.md) and [worktree lifecycle](../tech/cli/cli-worktree.md).
