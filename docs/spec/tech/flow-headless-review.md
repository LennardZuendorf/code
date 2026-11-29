---
type: tech
applies: ["crates/vibe-flow/**", "crates/vibe/**", ".vibe/run/flow/**"]
updated: 2026-11-29
---
# Headless independent review
Design for MS-FLOW-04 in the [runner contract](milestone-flow-runner-contract.md), decided in [D51](../decisions/d51-the-task-is-the-work-unit.md). It reuses the [trusted verification receipt](flow-trusted-verification.md) and adds no second mint path. Nothing here exists yet.
## Review is a check
The Flow writer spawns the reviewer itself, as one entry in the approved scope's check list marked `kind: review`. The receipt already records each check's argv, cwd, exit code and output digest as observed, and re-derives `candidate.worktree` before the first check and after the last. A reviewer that mutates the tree therefore invalidates its own receipt, on every host, with no host sandbox needed.
A receipt whose review check ran as a writer-spawned process distinct from the implementing session is `review.independent = true`. Any other receipt keeps `independent = false` and fails `verification_not_independent` at a scope that requires it.
## Dispatch
One adapter per host: `dispatch(prompt, cwd, scope) -> exit + output`. The prompt carries the approved plan units and the diff range of the candidate. The adapter runs the host non-interactively with stdin closed (a headless CLI inside a read loop eats the loop's input) and a read-only scope. Which host command and which read-only flags work is proven per host in [#106](https://github.com/LennardZuendorf/vibe/issues/106), not assumed here.
The default reviewer host differs from the implementer's host when two hosts are configured. That is a recommendation, not an enforced rule: one host can review its own work in a fresh session.
## Findings
The reviewer returns JSON on stdout: a list of `{severity, file, line, claim, evidence}`, `severity` is `blocking` or `advisory`. The producer parses it against a `review-findings` schema.
- Any `blocking` finding makes the verdict `gaps_found` and the default route `feature.impl` (or `quick.fix`). The ship gate shows the finding; crossing it anyway needs an explicit human waiver, recorded in the approval and bound to the receipt.
- Unparseable output, a spawn failure or a timeout is `inconclusive`, a refusal, never a pass.
- Findings are data. They are shown to the human and the implementer and never injected as orders.
## Binding and tasks
The review receipt binds the same candidate, plan, scope and revision as the verification receipt, and its `receipt_id` joins the ship approval. A candidate change invalidates both.
For a task with several repo members, `vibe task review <name>` reviews each member candidate in its own worktree. Ship readiness needs a current independent review for every member, and the group result lists each failure.
## Decided
- Findings inform and the human decides: a blocking finding can be waived explicitly at the ship gate, and the waiver is recorded.
- Independent means a separate, fresh process the writer spawns. A different host is the default recommendation, not a rule.
- The findings schema is versioned with the receipt schema.

[Runner contract](milestone-flow-runner-contract.md) · [Trusted verification](flow-trusted-verification.md) · [Product requirements](../concepts/milestone-autonomous-flow.md)
