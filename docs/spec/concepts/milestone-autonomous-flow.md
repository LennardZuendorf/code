---
type: concept
updated: 2026-11-29
---

# Autonomous Flow execution

A maintainer can approve a scoped plan, let agents work unattended within that scope and return to an intelligible verification result.

## Requirements

### Requirement: MS-FLOW-01 — Run bounded approved work
Flow SHALL dispatch eligible units (plan rows) from an approved plan on the reference host. It SHALL track results, bound retries and report progress, blockers and remaining work.

#### Scenario: Retry a fixable failure
- **GIVEN** a unit fails a configured check without exhausting its retry budget
- **WHEN** Flow classifies the failure as retryable within the approved scope
- **THEN** it records the failure and retries the unit while retaining its attempt history

### Requirement: MS-FLOW-02 — Resume safely
Flow SHALL persist enough state to resume interrupted runs. It SHALL reconcile unresolved work or effects before dispatching a duplicate attempt.

#### Scenario: Recovery after an interrupted worker
- **GIVEN** a worker was interrupted after writing a result or starting an effect
- **WHEN** the run resumes
- **THEN** Flow checks the recorded attempt and candidate, reuses a valid result, and escalates an effect whose status remains uncertain

### Requirement: MS-FLOW-03 — Enforce verification and approval
Flow SHALL hold the two human gates. Ship readiness SHALL depend on trusted checks of the exact candidate. Flow SHALL stop on changed scope, exhausted retries, stale evidence or missing approval.

#### Scenario: Candidate changes after verification
- **GIVEN** a trusted check passed on candidate A
- **WHEN** the worktree changes to candidate B
- **THEN** Flow withholds ship readiness until the new candidate has its own evidence and applicable approval

### Requirement: MS-FLOW-04 — Review independently and headlessly
Flow SHALL run an independent review of each candidate through a fresh, read-only reviewer process that the Flow writer spawns. Ship readiness SHALL require a current review receipt for the exact candidate. A reviewer SHALL NOT write the receipt or approve its own findings.

#### Scenario: The reviewer reports a blocking finding
- **GIVEN** a candidate passed its checks and a headless reviewer reports a blocking finding
- **WHEN** the review result is recorded
- **THEN** Flow withholds ship readiness, shows the finding to the human and routes the work back to implementation

## Acceptance scope

Show start, dispatch, retry, recovery, verification, headless review and stop for human ship approval on one host and one repo. TUI and advisory signals do not supply enforcement authority.

[Milestones](product-milestones.md) · [Technical contract](../tech/milestone-flow-runner-contract.md)
