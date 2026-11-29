---
type: decision
updated: 2026-11-29
---

- **D53 — One orchestrator session, guided not replaced.** The session the developer works in is the orchestrator. It plans, delegates to its host's own subagents and talks to the human. Vibe guides it with orders, state, boundaries and gates through the Flow writer, and never runs the work loop itself.
  - **Independent checks are the exception.** Vibe starts a process of its own only for verification and review, because a check is independent only if its author did not run it ([D51](d51-the-task-is-the-work-unit.md), [headless review](../tech/flow-headless-review.md)).
  - **No unattended runner as a goal.** Headless continuation across many units is an extension at most. It must use the same writer, receipts and gates, and the product is whole without it.
  - **Flow records, the session delegates.** Flow records the unit results the session reports as claims, bounds retries, reconciles an interrupted session on resume, and holds the two human gates.
  - **Consequence.** The runner milestone becomes guided orchestration: orders, a record of attempts, recovery and gates. Host-confinement proof is needed for independent checks, not for the whole work loop.
