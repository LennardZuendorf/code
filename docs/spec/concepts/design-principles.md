---
type: concept
updated: 2026-11-29
---

# Design Principles

1. **The current state should be obvious.** An agent and a human should be able to tell what flow is active, what phase comes next, and which files are in scope without reconstructing history.
2. **The workflow should feel guided, not trapped.** Warnings and legal next states should make the right path easy while preserving escape hatches for recovery.
3. **Delegation should be explicit.** When `flow` uses another skill, it names the output path and expected artifact so the delegated skill cannot invent its own file layout.
4. **Adapter copy should be boring.** Codex, Claude Code, and OpenCode wording may differ, but their rules should point back to the same tool and spec-root contracts.
5. **Each concern is legible alone.** Memory, flow, steering and tasks each answer one question and fail visibly, never silently, when another is absent.
6. **The gate is a mechanism, not a request.** A human gate is enforced by the state-machine writer refusing an unconfirmed edge, never by a hook or prose asking nicely.
7. **Vibe advises; only the writer refuses.** Everything degrades to an advice line. The hard refusals are the writer's gates and a mid-flow `task remove`.
