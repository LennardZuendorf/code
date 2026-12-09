---
name: task
description: >-
  Start, inspect, archive or remove an isolated task workspace. Use this ALWAYS for work across repositories or work needing its own folder and cursor. A task may also contain one repository. This is not a flow state or a review.
user-invocable: true
argument-hint: "[start <id>|list|status [<id>]|archive <id>|remove <id>]"
allowed-tools: Read, Bash
compatibility: Required: vibe. Optional: none.
---

# task

## When to reach for a workspace

Reach for a task when the work:

- touches **two or more repositories** that must land on one branch, or
- needs an isolated workspace for one repository, or
- outlives one session and must **resume** rather than restart, or
- needs its spec folder **outside** every repository, so no checkout is left half-finished.

Do not reach for one for a single-repository change (the flow's own states are enough), and do
not treat a task as a review or a flow state. It is a wrapper: the task root is the flow root.

## The five verbs

```bash
vibe task start <id> [--repo <name>]... [--from <base>] [--branch <b>] \
                     [--brief <text>|--brief-file <path>]
vibe task list [--json]
vibe task status [<id>] [--json]
vibe task archive <id>
vibe task remove <id>
```

- **`start`** records the workspace, adds one worktree per repository, bootstraps the root and
  prints the next command. Re-running resumes an interrupted start; extra `--repo` names add
  repositories.
- **`list`** and **`status`** are read-only: phase, feature, uncommitted files, ahead/behind,
  recent ledger events, and `stale` after 14 days.
- **`archive`** moves uncommitted spec residue into the primary repository's archive before it
  removes the workspace.
- **`remove`** refuses only while the workspace is mid-flow or was not made by `start`. It removes the workspace and its worktrees, including dirty and ignored files; inspect them before removal.

An `<id>` matches `^[a-z0-9][a-z0-9-]{0,62}$`; the branch is `task/<id>` unless `--branch` is
given. Repositories must be registered `vibe-spec` projects. The commands are deterministic:
none of them composes a prompt or asks an agent to decide anything.

## Where state lives

```
$VIBE_WORKSPACES/<id>/          # default: ~/vibe-tasks/<id>/
  AGENTS.md  CLAUDE.md          # generated blocks
  .agents/flow                  # link to the primary repository's flow data
  .vibe/spec.json               # {"root":"spec"}
  .vibe/run/flow/               # the task's one flow cursor
  <repo>/                       # worktree on <branch>; empty, ignored .vibe/run/
```

The registry is `<store>/workspaces.json`; each workspace has one lock at
`<store>/workspace-<id>.lock`. Locks never expire by age: a killed command leaves its lock
behind, and `vibe doctor` names it. A task **carries its own flow cursor**, so `flow` runs
inside the workspace root; the machine version follows the task branch. Each repository
worktree keeps an empty, isolated `.vibe/run/`, so no repository cursor competes with it.

The human half — every refusal, destination and caveat of the five verbs — is
[README.md](README.md). The normative design is `docs/spec/decisions/d54-task-workspaces-and-the-full-vibe-cli.md`.