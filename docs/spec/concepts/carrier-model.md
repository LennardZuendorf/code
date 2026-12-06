---
type: concept
updated: 2026-12-05
---

# Carriers and hosts

Vibe is one product with one binary. It reaches an agent host through three carriers, from most to least portable:

1. **Files.** Root instructions, skills, MCP definitions and the spec itself. Every host reads these, so every capability has a file form.
2. **Verbs.** The CLI, which the session calls from the shell, and a thin MCP façade over the same functions. One verb surface serves every host.
3. **Hooks.** Optional enforcement and timely guidance where a host provides them. When a host lacks hooks, the writer is still the gate and the guidance degrades to files.

A host adapter declares which carriers it supports. Doctor reports the result and never calls a capability active before the host confirms it.

Supported hosts: Claude Code, Codex, Factory Droid, OpenCode, Hermes and OMP ([D52](../decisions/d52-one-product-four-concerns.md)). A new host is a new adapter against the same contract; no concern changes.

Install success is not enforcement. A host is enforcing only when its hooks are loaded and trusted by that host.
