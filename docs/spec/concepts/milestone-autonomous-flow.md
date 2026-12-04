---
type: concept
updated: 2026-12-04
---

# Guided Flow execution

A maintainer can approve a scoped plan, let one orchestrator session work through it under Flow's guidance and return to an intelligible verification result. The file keeps its old name for link stability ([D53](../decisions/d53-one-orchestrator-session-guided.md)).

## Requirements

### Requirement: MS-FLOW-01 — Guide bounded approved work
Flow SHALL give the orchestrator session its current orders and approved scope for each step. It SHALL record the unit (plan row) results the session reports, bound retries and report progress, blockers and remaining work.

#### Scenario: Retry a fixable failure
- **GIVEN** the session reports a unit failed a configured check without exhausting its retry budget
- **WHEN** Flow classifies the failure as retryable within the approved scope
- **THEN** it records the failure and directs a retry while retaining the unit's attempt history

### Requirement: MS-FLOW-02 — Resume safely
Flow SHALL persist enough state for a new session to resume interrupted work. It SHALL reconcile unresolved work or effects before directing a duplicate attempt.

#### Scenario: Recovery after an interrupted session
- **GIVEN** a session was interrupted after a unit wrote a result or started an effect
- **WHEN** a new session resumes the task
- **THEN** Flow checks the recorded attempt and candidate, reuses a valid result, and escalates an effect whose status remains uncertain

### Requirement: MS-FLOW-03 — Enforce verification and approval
Flow SHALL hold the feature flow's two human gates, plan and ship. Ship readiness SHALL depend on trusted checks of the exact candidate. Flow SHALL stop on changed scope, exhausted retries, stale evidence or missing approval.

#### Scenario: Candidate changes after verification
- **GIVEN** a trusted check passed on candidate A
- **WHEN** the worktree changes to candidate B
- **THEN** Flow withholds ship readiness until the new candidate has its own evidence and applicable approval

### Requirement: MS-FLOW-04 — Review independently and headlessly
Flow SHALL run an independent review of each candidate through a fresh, read-only reviewer process that the Flow writer spawns. Ship readiness SHALL require a current review receipt for the exact candidate. A reviewer SHALL NOT write the receipt or approve its own findings. A human MAY waive a blocking finding explicitly at the ship gate, and the waiver SHALL be recorded.

#### Scenario: The reviewer reports a blocking finding
- **GIVEN** a candidate passed its checks and a headless reviewer reports a blocking finding
- **WHEN** the review result is recorded
- **THEN** Flow withholds ship readiness, shows the finding to the human and routes the work back to implementation

## Acceptance scope

Show start, orders, unit delegation, retry, recovery, verification, headless review and stop for human ship approval on one host and one repo. The session, not Flow, delegates the work. TUI and advisory signals do not supply enforcement authority.

[Milestones](product-milestones.md) · [Technical contract](../tech/milestone-flow-runner-contract.md)
