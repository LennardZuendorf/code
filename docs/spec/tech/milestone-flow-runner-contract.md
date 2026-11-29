---
type: tech
applies: ["crates/vibe-flow/**", "flow/**"]
updated: 2026-11-29
---

# Trusted Flow runner contract

Build on the existing [v2 runtime](rust/rust-flow-runtime.md). The Flow writer
owns legal edges and gated transitions. The orchestrator session and all UI entry
points use that owner. Per [D53](../decisions/d53-one-orchestrator-session-guided.md)
the session delegates the work to its host's subagents and Flow records, bounds and
gates it; Flow spawns a process itself only for an independent check. "Runner"
below means that record-and-gate loop. Reference-host capability for independent
checks must be proven before enabling them.

## Contracts

- Persist run ID, revision, approved plan/scope, unit and attempt identity,
  candidate identity, outcome and pending next action. Check revision on writes.
  A unit is a plan row; the schema still spells it `task_id` ([D51](../decisions/d51-the-task-is-the-work-unit.md)).
- Distinguish worker reports and advisory signals from trusted evidence.
  Verification binds the actual trusted producer, check result, run and exact
  candidate. A worker cannot attest its own readiness merely by writing a result.
- Bind human decisions to the approved scope and relevant revision or candidate.
  Candidate mutation invalidates evidence tied to the old candidate. The writer
  checks expected evidence and approval immediately before the gated transition.
- Review independently: the writer spawns a fresh read-only reviewer as a check
  and mints the receipt; the runner may request it, never write it
  ([headless review](flow-headless-review.md)).
- Dispatch from the approved unit set using the proven host scope boundary.
  Keep retries bounded, report exhausted attempts and reconcile interrupted
  dispatches before replay. Missing authority or uncertain effects stop progress.
- Surface paused reason, pending task and evidence references for CLI consumers.
  Advisory signal or instruction payloads confer no permission.
- Run negative tests for forged results, stale revision, changed scope, duplicate
  resume, verification failure and declined human approval.

## Open design

[#101](https://github.com/LennardZuendorf/vibe/issues/101) decides trusted
collection and scoped actions, in [trusted verification receipts](flow-trusted-verification.md).
[#106](https://github.com/LennardZuendorf/vibe/issues/106)
chooses the reference host and checkpoint/retry policy. Avoid promising
universal host confinement. The TUI uses the same writer and outcomes.

[Milestones](../concepts/product-milestones.md) · [Product requirements](../concepts/milestone-autonomous-flow.md)
