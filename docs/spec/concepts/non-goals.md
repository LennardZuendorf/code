---
type: concept
updated: 2026-11-29
---

# Non-Goals

- **Not a harness.** Vibe runs no model loop, no second orchestrator and no UI beyond its CLI.
- **Not a replacement for host delegation.** The session delegates to its host's own subagents. Vibe starts a process only for an independent check.
- **Not a tracker.** A task is a working environment, not a backlog item. Backlogs stay in an external tracker.
- **Not the OpenSpec layout or CLI.** Vibe adopts OpenSpec's requirement and scenario grammar for interchange and keeps its own root, document model and commands.
- **Not a model-enforced gate.** Signals, including any future model, are advisory. Only the writer and the guard refuse.
- **Not a second context budget.** Injected text stays inside its trigger-class budget so vibe never crowds out the work it serves.
- **Not a disk scanner.** Cross-repo visibility reads one registry of known repos, never a filesystem sweep.
- **Not tied to one host.** Supported hosts share one adapter contract, and committed memory reads plain for any agent or none.
- **Not a general-purpose framework.** Vibe is one CLI, Markdown memory and file contracts, not a platform for arbitrary agent tooling.
