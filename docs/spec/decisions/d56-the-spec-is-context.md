---
type: decision
updated: 2026-12-04
---

# D56 — The spec is context; features conform to it

**Decision:** the spec root is the context an agent needs to change the code in line
with the project's goals: architecture shape, requirements, concepts and principles,
and long-horizon lifecycle milestones. Vibe practises context-driven engineering. The
feature flow delivers plan-driven work checked against that context. A feature reads
the spec; it never changes it.

Seven clauses.

- *Rules vs description.* Rules are principles, requirements, decisions and
  milestones. Only `strategy.spec` and `setup.apply` write them. The description of
  the code is architecture, contracts and components. `strategy.spec` writes it, and
  `feature.compound` may write only the shape changes the approved design declared.
- *Conformance.* `feature.design` reads the spec when a root exists and records a
  Context section (`Serves:` and `Constrained-by:`, or `none`). Verify review checks
  the change against the cited rules. Missing context is a suggestion, never a block.
- *Spec tension.* A feature that conflicts with a rule conforms, or raises the
  conflict as `questions/tension-<slug>.md`. A feature never resolves it. The note is
  branch-local: strategy resolves it, or its text moves to the PR body or an issue,
  and the note is deleted. `check-drift --pre-merge` fails while one remains.
- *Direction gate.* `strategy.brainstorm>strategy.spec` is a human gate: the human
  approves the direction before rules change.
- *No spec root.* A repo without a spec root is spec-less mode, not an error
  ([spec-less-mode](../features/spec-less-mode/product.md)): setup and quick run,
  quick lessons stay in the receipt, and strategy and feature need `vibe spec init`.
  With a root, a design whose change no rule constrains records `Context: none`.
- *Not a backlog.* The root plan holds milestones and current focus. Feature status
  comes from the feature layer (`vibe-spec feature status`), not from root rows.
- *Carried.* The `check-drift` plan-row rule (every live fallback feature folder
  named in the root plan) contradicts the backlog clause. It retires in a follow-up
  together with its frozen oracle pin; until then fallback features keep their row.
  Policy guards the hubs and `decisions/`; rule notes under `concepts/` rely on
  the orders and review until a follow-up guards them.

**Why:** a spec that features rewrite drifts towards whatever was built last and
stops constraining the next change. Keeping rules strategy-owned keeps them a
reference point for review.

**Instead of:** promoting feature decisions into the root at every compound, and
`feature → strategy` back-edges inside one flow.

Narrows the compound clause of [D46](d46-promote-then-delete.md): promotion still
runs, limited to declared shape changes and lessons.
