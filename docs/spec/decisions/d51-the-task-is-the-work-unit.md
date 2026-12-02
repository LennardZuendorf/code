---
type: decision
updated: 2026-11-29
---

- **D51 — The task is the work unit (v0.5).** `vibe task` is the user-facing noun for one unit of work, a feature or a quick fix. A task owns one git worktree per member repo, one flow cursor per worktree, and the feature or quick-fix context. It replaces D41's `vibe worktree` naming and the "workspace" noun; a git worktree stays the mechanism.
  - **Verbs.** `new`, `list`, `status`, `review`, `remove`, `archive`. `new` provisions the worktrees, bootstraps config and sets the cursor to `feature.design`, or to `quick.triage` with `--quick`. D41 behavior holds: the mid-flow `remove` refusal is the only hard refusal; everything else advises.
  - **Members.** A task with several `--repo` members keeps independent Git branches, histories and cursors. One member owns the feature artifacts (one writer per feature, [D49](d49-the-spec-root-stays-the-durable-owner.md)); the others link to them. Aggregate status and ship readiness are derived from the members' cursors and receipts, never stored. The manifest layout stays with [#109](https://github.com/LennardZuendorf/vibe/issues/109).
  - **Vocabulary.** A *task* is the working environment. A *unit* is a plan row (`<feature>/n`) the runner dispatches; superpowers plans call the same row a "task". The runtime schema keeps `task_id`, `task_state` and `task-result` until its next version; prose says "unit (schema: `task_id`)".
  - **Review.** Independent review is headless: the Flow writer spawns a fresh read-only reviewer as a check and mints the receipt itself. See [headless review](../tech/flow-headless-review.md).
  - **Unchanged names.** `vibe space` stays the personal global layer. File names, `MS-WS-*` requirement IDs and issue numbers stay for link stability; only prose changes.
