---
type: decision
updated: 2026-11-29
---

- **D20 — Contracts are the only coupling.** Versioned schemas + goldens in `contracts/`; tools exchange files under `.vibe/` plus one soft probe call, never imports. [D52](d52-one-product-four-concerns.md) replaces this between concerns inside the product; contracts still bind persisted formats and the host boundary.
