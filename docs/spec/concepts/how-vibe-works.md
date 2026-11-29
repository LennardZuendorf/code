---
type: concept
updated: 2026-11-29
---

# How vibe works

Vibe is a thin layer around the agent harness you already use. It adds memory, steering, a workflow with gates, and isolated places to work. It runs no model loop of its own and has no UI beyond its CLI.

## One orchestrator session

You work in one harness session. That session orchestrates: it plans, delegates to the host's own subagents and talks to you. Vibe guides it: what state the work is in, what the next step is, what it may touch, what needs your approval. Vibe starts a process itself only for an independent check, because a check is independent only if its author did not run it ([D53](../decisions/d53-one-orchestrator-session-guided.md)).

## Four concerns, one product

- **Memory** — what is true and why: the spec, feature design and plan artifacts, and lessons, per project and personal. Durable, readable by any agent or none.
- **Flow** — how work progresses: phases, human gates, evidence and review. One writer owns the state.
- **Steering** — how the session is guided: shared configuration and root instructions in every host, plus small guidance at the right moment.
- **Tasks** — where work happens: one isolated working copy per repo and one cursor each, resumable, spanning repos when a change does.

**Hosts** carry the four concerns into Claude Code, Codex, OpenCode and Droid through [adapters](carrier-model.md). See [D52](../decisions/d52-one-product-four-concerns.md).

## A task, end to end

`design → plan →[you approve] → implement → verify and review →[you approve] → compound`

- **Design and plan** come from the planning method you choose, Superpowers by default or OpenSpec. Vibe decides where the result is recorded and when each step happens.
- **Implement** is the orchestrator's work with its subagents, inside the plan's scope.
- **Verify and review** observe the exact candidate. Review runs as a fresh, read-only process.
- **Compound** promotes durable facts into the spec and lessons into repo or personal memory, then cleans up the task.

## How trust works

- An agent's report is a claim. Only what the writer observes is evidence.
- Evidence binds to the exact candidate. Any change invalidates it.
- Review is independent of its author. Findings inform you; you decide.
- You approve twice: before implementation and before shipping. The writer will not cross either edge without it.

## How hosts differ

Every host gets the same files and verbs. Hooks add enforcement where a host offers them. Vibe reports what is active per host and never claims more.
