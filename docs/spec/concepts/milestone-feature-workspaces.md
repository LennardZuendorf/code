---
type: concept
updated: 2026-11-29
---

# Tasks across repos

A maintainer can start one task spanning several repositories without losing repository identity, branch ownership or project context. A task is the unit of work ([D51](../decisions/d51-the-task-is-the-work-unit.md)); this file keeps its old name and the `MS-WS-*` IDs for link stability.

## Requirements

### Requirement: MS-WS-01 — Group independent worktrees
Vibe SHALL create and list a task whose members are independent worktrees, one per repository, tied to one feature or quick fix. The task SHALL report each member's repository, base, branch, local status and selected feature backend.

#### Scenario: Open an Indexed and web task
- **GIVEN** the Indexed and web repositories are registered and the user selected their bases
- **WHEN** the task is created
- **THEN** both worktrees appear beneath one task and are on one shared branch name with independent histories

### Requirement: MS-WS-02 — Bootstrap and recover safely
Vibe SHALL apply the correct configuration in each checkout and set up the selected feature backend. It SHALL report partial creation and provide a safe retry or cleanup path.

#### Scenario: The second checkout cannot be created
- **GIVEN** one member is ready and the other member fails to bootstrap
- **WHEN** the user retries or requests cleanup
- **THEN** Vibe reports the state of each member and preserves unrelated worktrees and uncommitted user changes

### Requirement: MS-WS-03 — Verify the task as a group
Flow SHALL report per-repo results and require current verification evidence and a current independent review ([MS-FLOW-04](milestone-autonomous-flow.md)) for every scoped repository before the task can reach ship approval.

#### Scenario: One repository changes after checking both
- **GIVEN** both candidates have verification evidence and a review
- **WHEN** the web candidate changes
- **THEN** the task loses ship readiness and identifies the repository that needs fresh evidence

## Acceptance scope

Start, interrupt and resume one real two-repo task. Prove worktree isolation, task lookup, configuration idempotence, a per-repo failure, and the final human gate.

[Milestones](product-milestones.md) · [Technical contract](../tech/milestone-workspace-contract.md)
