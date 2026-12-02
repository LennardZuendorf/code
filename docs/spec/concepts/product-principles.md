---
type: concept
updated: 2026-11-29
---

# Product Principles

1. **A harness-light layer.** Vibe wraps the harness and never replaces it: no model loop, no UI, no second orchestrator.
2. **Guide one session.** The orchestrator session stays in charge of the work. Vibe supplies state, orders, boundaries and gates.
3. **Memory is durable, runtime is disposable.** The spec root is the single durable owner. Cursor and receipts are local and rebuildable.
4. **Files, then verbs, then hooks.** Every capability works from plain files. Typed verbs add precision. Hooks add enforcement only where a host offers them, and nothing correctness-critical hides behind one.
5. **One writer, real gates.** Workflow state changes through one writer. Human gates are mechanisms, not requests. Advice informs; only the writer refuses.
6. **Evidence is observed, never claimed.** An agent's report is a claim. Ship readiness rests on what the writer observed about the exact candidate.
7. **Judgment is independent.** What checks the work is not what produced it.
8. **The task is the unit of work.** A task is isolated, resumable and able to span repos.
9. **Compose, don't reimplement.** Planning methods such as Superpowers and OpenSpec own how a design is made. Vibe owns where it is recorded and when.
10. **Context is the scarce resource.** Say little, at the right moment. Enforce in code, explain in prose, never both. Data beats prose.
11. **Degrade visibly, never break.** A missing capability becomes one honest line. Doctor says what is active, unsupported or waiting.
12. **Personal first, shared by files.** Vibe optimizes for one developer across repos and hosts. Personal memory travels; repo memory wins on conflict.
