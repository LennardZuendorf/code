---
type: concept
updated: 2026-12-04
---

# Story

Agent harnesses are good at doing work and poor at remembering, sequencing and checking themselves. A developer who works across repos and across harnesses rebuilds context, conventions and approvals every session, and trusts an agent's report because nothing else is on offer.

Vibe is the layer that fixes this without becoming another harness. It keeps durable memory, project and personal, in plain files any agent can read. It steers the session you already use with shared configuration and small, timely guidance. It runs a workflow with human gates at plan approval, ship and strategy direction, where the agent's claims are checked by evidence the writer observed and by a reviewer that did not write the code. It gives each piece of work an isolated, resumable task, across repos when the change spans them.

One orchestrator session does the work. Vibe tells it where the work stands, what comes next and what needs a human, and it refuses to move on without one. Lessons from each task flow back into memory, so the next task starts better than the last.

The product is built for one developer first and stays forkable. It is a CLI and a set of files, with no interface to learn beyond the harness you already know.
