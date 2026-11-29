---
type: decision
updated: 2026-11-29
---

- **D37 — Packaging: the tool directory is the plugin.** Each of `spec/`, `flow/`, `instruct/` is a complete plugin; no build step, no generated payload. (superseded by D48 amended — the `vibe` binary embeds one plugin payload per agent family, rendered from shared templates at install; the three tool plugins are dropped.)
