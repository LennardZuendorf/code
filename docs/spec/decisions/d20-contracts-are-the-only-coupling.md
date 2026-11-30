---
type: decision
updated: 2026-11-29
---

- **D20 — Contracts are the only coupling.** Versioned schemas + goldens in `contracts/`; tools exchange files under `.vibe/` plus one soft probe call, never imports. [D52](d52-one-product-four-concerns.md) replaces this between concerns inside the product; contracts still bind persisted formats and the host boundary.

- **Amended 2026-11-29 (D54).** The tool crates still never link each other. The `vibe` front-door binary links `vibe-flow` and `vibe-spec` in-process and calls their buffered CLI entry points; its edges are exactly the `EMBEDDED` set that `vibe-parity` `check_graph` allows. See [D54](d54-task-workspaces-and-the-full-vibe-cli.md).
