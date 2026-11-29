---
type: tech
applies:
  - "crates/vibe/**"
  - "vibe/**"
updated: 2026-11-29
---

# Task workspaces (`vibe task`)

`vibe task` gives one task a folder with one git worktree per repository, all on one branch ([D49](../../decisions/d49-task-workspaces-and-the-full-vibe-cli.md), amends D41). Code: `crates/vibe/src/workspace/`. Registry and locks: [workspace registry](cli-registry.md).

```
<root>/<id>/             # root = flow root; <root> is $VIBE_WORKSPACES, else ~/vibe-tasks
  AGENTS.md  CLAUDE.md   # generated blocks; CLAUDE.md is a relative symlink
  .agents/flow           # symlink to the primary repo's flow data
  .vibe/                 # spec.json {"root":"spec"}, providers/, run/ (the one cursor)
  spec/docs/superpowers/{specs,plans}/   # task spec, outside every repo
  brief.md               # only when a brief was given
  <repo>/                # worktree on <branch>; own empty, ignored .vibe/run/
```

`<id>` matches `^[a-z0-9][a-z0-9-]{0,62}$`; the branch is `task/<id>` unless `--branch`. Repositories must be registered vibe-spec projects.

## Verbs

- `start <id> [--repo <name>]... [--from <base>] [--branch <b>] [--brief <text>|--brief-file <path>]` — records `creating` in the registry, adds each worktree, bootstraps, marks `ready`, prints `next: cd <ws> && claude`. A re-run resumes an interrupted start; extra `--repo` names add repositories. A detached `HEAD` without `--from` exits 2.
- `list [--json]` and `status [<id>] [--json]` — read-only: phase, feature, uncommitted files, ahead/behind, last ledger events, `stale` after 14 days. `creating` shows as `incomplete`. A bad row is a `problem` row; exit 1 when any exists. Contract: `contracts/task-status.schema.json`.
- `remove <id>` — refuses only mid-flow (root or repo cursor, unreadable cursor included) or an entry or folder `start` did not make. Dirty and ignored files warn first and go with their worktree; the branch stays. Removes repo worktrees, then recognised workspace files, then the registry entry.
- `archive <id>` — same refusals; moves uncommitted or ignored spec residue to `<main>/docs/spec/archive/<id>/` (task `spec/` to the primary repo under `workspace-spec/`), asserts `after == 0`, then removes. A destination collision moves nothing. A zero-residue workspace prints `archived 0 files`.

## Bootstrap

Skip-if-present and byte-stable. The root gets `vibe:workspace` (05), `vibe:lessons` (07: global library `<store>/spec/lessons.md` merged with repo lessons, repo wins) and the flow block. Tracked repo files are never rewritten. The cursor is seeded (`feature.design <id>`) only with a brief and only when absent. A repo without flow data gets one `advice:` line, not a cursor. The harness comes from the per-user projection; no `.claude/` tree is written.

## Locks and recovery

- **Order.** One per-workspace lock (`<store>/workspace-<id>.lock`) covers the whole `start`, `remove` or `archive`. The registry lock is taken inside, before the file is read, and held only for a read or the final write. `remove` and `archive` re-check under it that the entry is unchanged before dropping it.
- **No expiry.** vibe-core locks never expire by age. A killed run leaves its lock and the next run for that workspace waits (about a minute), then refuses with `verify the holder before manual recovery`.
- **Recovery.** Confirm the holder is gone, delete the named lock file, re-run the same command. A `creating` entry resumes; `remove` also cleans it.
- **Doctor.** `vibe doctor` prints one `workspace lock <path> (age ...)` line per `workspaces.lock` and `workspace-<id>.lock` in the store; an old one adds `owner liveness unverified`. It also reports a `CLAUDE_PROJECT_DIR` or `VIBE_ROOT` that points at another git worktree.
