---
type: decision
updated: 2026-11-29
---

- **D52 — One product, four concerns.** Vibe is one product with one CLI. Memory, Flow, Steering and Tasks are concerns inside it, kept apart by narrow interfaces, not by install boundaries. This supersedes the independence half of [D18](d18-three-tools-no-umbrella.md) (each tool a whole product), the file-only coupling of [D20](d20-contracts-are-the-only-coupling.md) between concerns, and the per-tool plugin and release-train framing of [D37](d37-packaging-the-tool-directory-is-the.md) and [D38](d38-one-installer-three-release-trains.md).
  - **Survives.** Committed memory is readable by any agent or none. Versioned contracts bind persisted formats and the host boundary. Degrade, never break. The writer is the gate.
  - **Seams.** A concern is a module with a small interface and its own tests. Calls between concerns are ordinary calls; contracts stay where a file or a host is on the other side.
  - **Hosts.** A supported host has an adapter and a capability matrix. Supported: Claude Code, Codex, OpenCode and Factory Droid. Hermes and OpenClaw are deferred until the adapter contract has proven itself on the four.
  - **Vocabulary.** Part and tech notes say "tool" where this decision says "concern": spec is Memory, flow is Flow, instruct is Steering, cli is Tasks and the front door. Those notes follow this decision until they are next edited.
  - **Mechanics.** Packaging and release mechanics follow from this decision and are designed in the installer slice ([#113](https://github.com/LennardZuendorf/vibe/issues/113)).
