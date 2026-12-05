# Task workspaces

`vibe task` gives one task its own folder. Inside it, every participating repository is a git
worktree on one shared branch, with a generated instruction block, a task-level spec folder
outside every repository, and one flow cursor. Work that is interrupted resumes instead of
restarting, and the main checkout is never left half-finished.

This is a **CLI surface with an agent-facing half**. The five verbs are deterministic commands;
none of them composes a prompt or asks an agent to decide anything. The agent-facing half is
[SKILL.md](SKILL.md) (shipped as the `task` skill): when to reach for a workspace, the five
verbs, where state lives, and the fact that a task carries its own flow cursor. This README is
the human half: every refusal, destination and caveat the skill only summarises.

Normative design: [docs/spec/tech/cli/cli-worktree.md](../docs/spec/tech/cli/cli-worktree.md)
and [D54](../docs/spec/decisions/d54-task-workspaces-and-the-full-vibe-cli.md).

## Commands

```bash
vibe task start <id> [--repo <name>]... [--from <base>] [--branch <b>] \
                     [--brief <text>|--brief-file <path>]
vibe task list [--json]
vibe task status [<id>] [--json]
vibe task remove <id>
vibe task archive <id>
```

- **`start`** records the workspace as `creating`, adds one worktree per repository, bootstraps
  the root, marks it `ready`, and prints `next: cd <ws> && claude`. Re-running resumes an
  interrupted start; extra `--repo` names add repositories.
- **`list`** and **`status`** are read-only: phase, feature, uncommitted files, ahead/behind,
  recent ledger events, and `stale` after 14 days. A bad row is a `problem` row and exits 1.
- **`remove`** refuses only when the workspace is mid-flow or was not made by `start`. Dirty and
  ignored files warn first and go with their worktree; the branch stays.
- **`archive`** has the same refusals, then moves uncommitted or ignored spec residue into the
  primary repository's spec archive, proves nothing is left, and removes the workspace.

An `<id>` matches `^[a-z0-9][a-z0-9-]{0,62}$`; the branch is `task/<id>` unless `--branch` is
given. Repositories must be registered `vibe-spec` projects.

## Where state lives

```
$VIBE_WORKSPACES/<id>/          # default: ~/vibe-tasks/<id>/
  AGENTS.md  CLAUDE.md          # generated blocks; CLAUDE.md is a relative symlink
  .agents/flow                  # symlink to the primary repo's flow data
  .vibe/spec.json               # {"root":"spec"}
  .vibe/run/                    # the one flow cursor for the task
  brief.md                      # only when a brief was given
  <repo>/                       # worktree on <branch>; empty, ignored .vibe/run/
```

The registry is `<store>/workspaces.json`; each workspace also has one lock at
`<store>/workspace-<id>.lock`. vibe-core locks never expire by age, so a killed command leaves
its lock behind and the next run for that workspace waits, then refuses with "verify the holder
before manual recovery". `vibe doctor` names every such lock.

## Relation to flow

The workspace root is the flow root, so a task carries its own flow cursor at
`<workspace>/.vibe/run/flow/` and the root links the primary repository's flow data. The machine
version therefore follows the task branch. Each repository worktree keeps an empty, isolated
`.vibe/run/`, so a repository cursor never competes with the task's one cursor. All repositories
of a task share one branch name; per-member cursors and independent branches are out of scope
for this design (D54 narrows D51).

`--quick`, `--feature` and `review` are not task verbs. Review is its own capability
([review/](../review/README.md)); the flow's verify state calls it.
