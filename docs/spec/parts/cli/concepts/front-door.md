---
type: concept
updated: 2026-11-29
---

# Front Door (v0.5)

Current source implements C0 shared configuration under `vibe config` and
embedded `vibe spec`; `vibe hook session-start` remains the runtime entry.
The old configuration commands are removed without aliases.
See [binary contract](../../../tech/cli/cli-binary.md).

The queued C1–C6 arc grows `vibe` into the one product CLI that embeds the
concerns and owns the capabilities that cut across them: task lifecycle
(`vibe task`, D51), global lessons, cross-repo visibility, and global blocks
([D52](../../../decisions/d52-one-product-four-concerns.md)). The repo registry,
task contracts, global-spec merge semantics, and degrade rules:
[tech-cli.md](../../../tech/cli.md).
