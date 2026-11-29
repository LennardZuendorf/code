---
type: concept
updated: 2026-11-29
---

# Concern Boundaries

Each concern owns one question and does not answer the others. Coupling between concerns goes through a narrow interface. In the plan, cross-concern order is a whole-feature gate, never a unit-to-unit edge.

| Concern | Owns | Does not own |
|---|---|---|
| Memory | The spec root, feature artifact backends, lessons (project and personal), validation | Workflow state; how a session is steered |
| Flow | Phases and legal edges, the writer, gates, evidence, review | The content of designs and plans; how the orchestrator delegates |
| Steering | Configuration projection, root instructions, injected guidance | What is true (reads Memory); what is allowed (asks the writer) |
| Tasks | Working copies, per-repo cursors, the registry, bootstrap, cleanup | The design or plan inside a task |
| Hosts | Adapters, the capability matrix, install, upgrade and uninstall | Any workflow decision |

Shared, owned by no concern: the neutral core and the versioned contracts for persisted formats and the host boundary.
