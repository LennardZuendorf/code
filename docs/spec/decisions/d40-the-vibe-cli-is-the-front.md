---
type: decision
updated: 2026-11-29
---

- **D40 — The vibe CLI is the front door (v0.5).** Target architecture: one `vibe` binary dispatches to the three tool binaries and owns the cross-tool capabilities (task, space, global blocks; [D51](d51-the-task-is-the-work-unit.md) renamed worktree to task). The three tools stay independent and alone-installable; "no umbrella ever" retires, "no mandatory bundle" replaces it. Supersedes D18's umbrella clause. Current source delivers shared configuration under `vibe config`, stable `vibe hook session-start`, and embedded `vibe spec`; general peer dispatch, tasks and Spaces remain C1–C6 targets. Live contract: [the vibe binary](../tech/cli/cli-binary.md).

- **Amended 2026-11-29 (D54).** `vibe` now also links `vibe-flow` and `vibe-spec` in-process and adds `vibe flow ...` beside `vibe spec ...`; the task capability ships as `vibe task start|list|status|remove|archive`. The standalone tool binaries stay until F22/F23 decide their retirement. See [D54](d54-task-workspaces-and-the-full-vibe-cli.md).
