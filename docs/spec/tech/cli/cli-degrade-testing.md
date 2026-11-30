---
type: tech
applies:
  - "crates/vibe/**"
  - "vibe/**"
updated: 2026-11-29
---

# Degrade rules, contracts, testing

The following registry and lifecycle rules govern queued C1, C4 and C5 and the shipped task workspaces.
Current C0 configuration and embedded spec behavior is in [the binary contract](cli-binary.md);
task workspaces are in [worktree lifecycle](cli-worktree.md).

- A host lacks a carrier (hooks, MCP) → the adapter degrades to files and
  `vibe config doctor` names the missing capability; no command fails.
- Not a git repo (and no `--repo`) → `task start` exits 1 with one line.
- No registry / empty registry → `space list` prints "no repos registered",
  exit 0.
- Global library absent → merged answers equal repo-only answers; absence is
  a clean state, not a warning.
- Registry entry points at a moved/deleted path → one warning line, entry
  kept; repair is re-init or `--uninstall`, never a destructive guess. A
  workspace whose folder or cursor is gone becomes a `problem` row in
  `task list`/`status`, never an abort.

## Contracts touched

- **Spec JSON v1** gains an additive `global: true` flag on `lessons-for`
  (additive-only within major, per [tech-contracts.md](../contracts.md)).
- **Payload v1, marker grammar v1, provider manifest v1** — unchanged;
  `space` and `task` inject through existing channels only.

## Testing posture

New code, not a port — no oracles. The house rules apply: every check
asserts its own population (registry floor, residue floor ≥1 before "archived
0 files" can pass); refusal paths get discriminating tests (the mid-flow
`remove` refusal must fail if replaced by a naive `rm -rf`); `task start`
is tested from a fresh non-git target and a bare `mktemp -d` clone (the
stranger-eval rule); per-user commands are asserted from a main checkout and
two linked worktrees (#105). Lock-hold and kill-recovery behaviour is proven
in-process and with a real killed process ([lessons](../../lessons.md)).
