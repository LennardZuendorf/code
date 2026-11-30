---
type: decision
updated: 2026-11-29
---

- **D37 — Packaging: the tool directory is the plugin.** Each of `spec/`, `flow/`, `instruct/` is a complete plugin; no build step, no generated payload. [D52](d52-one-product-four-concerns.md) retires the per-tool plugin framing; packaging follows the installer slice.
