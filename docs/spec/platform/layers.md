---
type: platform
updated: 2026-11-29
---

# Layers

| Layer | Owns | Carrier |
|---|---|---|
| Memory | The spec root, feature artifacts, lessons, managed instruction blocks, project config | Repo, committed; personal tier in the user store |
| Flow | State machine, cursor, writer, gates, evidence, review | The `vibe` CLI |
| Steering | Configuration projection, root instructions, injected guidance, budgets | The `vibe` CLI and host files |
| Tasks | Worktrees, per-repo cursors, the registry, bootstrap and cleanup | The `vibe` CLI |
| Core | Root resolution, atomic writes, marker grammar, hook input parsing | Internal to the CLI |
| Contracts | Versioned formats for persisted state, payloads and the host boundary | Schemas and golden fixtures |
| Hosts | Adapters, hook shims, plugin manifests, the installer | Per-host files and the installer |

Each row maps to a concern in [concern boundaries](../concepts/feature-boundaries.md), except Core, Contracts and Hosts, which serve all concerns.
