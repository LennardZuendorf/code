---
type: tech
applies:
  - "crates/vibe/**"
  - "vibe/**"
updated: 2026-11-29
---

# Task lifecycle

`vibe task` ([D51](../../decisions/d51-the-task-is-the-work-unit.md)) — one unit of
work, a feature or a quick fix. A task owns one git worktree per member repo,
with runtime state isolated per worktree. The v0.4 cursor already resolves per
project root, so isolation needs no new mechanism — each worktree is its own
root with its own gitignored `.vibe/run/`. The file keeps its old name for link
stability.

- `new <name> [--feature <f> | --quick] [--repo <r>]… [--from <branch>]` —
  `git worktree add` per member, then bootstrap inside each new worktree:
  `.vibe/spec.json` pointing at the repo's spec root (worktrees share
  committed memory via git), each installed tool's `init` for config and
  AGENTS.md blocks, `.vibe/run/` seeded empty. Then set the cursor to
  `feature.design`, or `quick.triage` with `--quick`. Refuses when a task of
  that name already exists.
- `list`, `status [<name>]` — tasks with their members, each cursor
  (flow/phase/feature), uncommitted-file count, days since last ledger event.
  Staleness is advisory, never a gate.
- `review <name>` — run the [headless review](../flow-headless-review.md) on
  each member candidate. It asks the Flow writer to mint the receipt; the
  command never writes one.
- `remove <name>` — refuses while any member's cursor is mid-flow (suggest
  compound or `state set idle`), then removes the worktrees and run dirs;
  deregisters. Preserve uncommitted or unowned work as required by the
  [multi-repo task contract](../milestone-workspace-contract.md).
- `archive <name>` — compound-time: moves uncommitted `features/<name>/`
  spec residue to the main checkout, then removes. Committed spec edits
  travel by branch merge; `archive` exists for the residue git does not
  carry.

A task with several members extends this single-repo lifecycle; the member
manifest and artifact ownership are in the contract above.
