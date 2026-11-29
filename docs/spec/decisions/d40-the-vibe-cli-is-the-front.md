---
type: decision
updated: 2026-11-29
---

- **D40 — The vibe CLI is the front door (v0.5).** One `vibe` binary dispatches to the three tool binaries and owns the cross-tool capabilities (worktree, space, global blocks). The three tools stay independent and alone-installable; "no umbrella ever" retires, "no mandatory bundle" replaces it. Supersedes D18's umbrella clause.

- **Amended 2026-11-29 (D49).** "Dispatches to the three tool binaries" now also means in-process: `vibe` links `vibe-flow` and `vibe-spec` and adds `vibe flow ...` beside `vibe spec ...`. The worktree capability ships as `vibe task`. The standalone tool binaries stay until F22/F23 decide their retirement. See [D49](d49-task-workspaces-and-the-full-vibe-cli.md).
