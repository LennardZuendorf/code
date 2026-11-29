---
type: decision
updated: 2026-11-29
---

- **D20 — Contracts are the only coupling.** Versioned schemas + goldens in `contracts/`; tools exchange files under `.vibe/` plus one soft probe call, never imports.

- **Amended 2026-11-29 (D49).** The tools stay separate crates and the tool crates never link each other. The `vibe` front-door binary may link every tool crate in-process (`vibe-flow`, `vibe-spec`) and call their buffered CLI entry points; its edges are exactly the `EMBEDDED` set that `vibe-parity` `check_graph` allows. File contracts under `.vibe/` remain the coupling between tools. See [D49](d49-task-workspaces-and-the-full-vibe-cli.md).
