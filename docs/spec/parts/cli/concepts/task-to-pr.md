---
type: concept
updated: 2026-11-29
---

# One command from task to PR

The end goal (owner, 2026-11-28, tracker #139): open a terminal in a codebase folder, run one `vibe` command with a task, and let the agent do the rest.

## The arc

1. **Workspace.** `vibe task start <id> --repo ... --brief ...` creates a task folder with one worktree per repository on a shared branch ([worktree lifecycle](../../../tech/cli/cli-worktree.md)).
2. **Injected context.** The workspace `AGENTS.md` carries the workspace picture, the global lessons merged with each repo's lessons, and the flow contract. Skills, commands and hooks come from the per-user projection ([D48](../../../decisions/d48-global-store-and-projection.md)).
3. **Spec first.** With a brief, the cursor starts at `feature.design`, so the first prompt puts the agent into spec writing. The task spec lives outside every repository and is the record.
4. **Gates by subagents.** The agent drives design, plan, impl, verify and compound. The human gates stay: plan to impl, and verify to ship ([D17](../../../decisions/d17-the-gate-lives-in-the-writer.md)).
5. **PR.** At the ship gate the agent raises the pull request and watches it (CI, review comments) until it is merged or closed.
6. **Close.** `vibe task archive <id>` saves uncommitted spec residue, then removes the workspace.

## What ships

Steps 1 to 3 and 6, plus the progress view (`vibe task list` and `status`), ship as `vibe task` ([D54](../../../decisions/d54-task-workspaces-and-the-full-vibe-cli.md)). `start` prints `next: cd <ws> && claude`; it does not launch the harness.

## What is open

- Step 4 as an unattended loop that resumes after an interruption (#106).
- Step 5, the ship-gate PR raise and watch (#138).
- Global-library editing and promotion (`space lessons promote|edit`, #46) and global blocks (#47).

Sequence and status: [the CLI arc](cli-feature-sequence.md).
