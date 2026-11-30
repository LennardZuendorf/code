---
type: concept
updated: 2026-11-29
---

# Requirements

At a project level, vibe must:

1. **One product, one install.** One CLI installs, upgrades and removes everything vibe adds, and touches only what it owns.
2. **Supported hosts share one contract.** Claude Code, Codex, OpenCode and Droid each get an adapter. Doctor says per host what is active, unsupported or awaiting consent.
3. **Memory is portable.** The spec and instruction blocks are Markdown, readable by any agent or none.
4. **One durable owner.** The spec root owns durable facts. Feature artifacts from the chosen planning method are promoted into it, then removed.
5. **Guide one session.** The orchestrator session receives its current orders, scope and next step. Vibe never runs the work loop.
6. **The writer is the gate.** Legal edges and the two human gates are enforced by the one writer, not by prose.
7. **Evidence is observed.** Ship readiness rests on checks the writer ran against the exact candidate.
8. **Review is independent.** A fresh, read-only reviewer examines each candidate. Its findings inform the human.
9. **Tasks isolate work.** A task is a worktree per repo with one task cursor, bootstrapped config, resume and cleanup.
10. **Personal memory travels.** Lessons and instruction blocks follow the user across repos and hosts. Repo memory wins on conflict.
11. **Steering is budgeted.** Guidance is layered, trigger-classed and size-limited, and live state stays out of session start.
12. **Enforce in code, explain in prose.** Prose may point to a coded rule and never restates it.
13. **Degrade, never break.** Missing binaries, networks, trees or host capabilities produce a visible line, not a failed session.
14. **Strictness ratchets.** Every check ships warn-first and becomes an error only after migration.
