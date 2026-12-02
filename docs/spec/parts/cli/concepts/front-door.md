---
type: concept
updated: 2026-11-29
---

# Front Door (v0.5)

Current source implements C0 shared configuration under `vibe config`,
embedded `vibe spec` and `vibe flow`, and `vibe task` ([D54](../../../decisions/d54-task-workspaces-and-the-full-vibe-cli.md)); `vibe hook session-start` remains the runtime entry.
The old configuration commands are removed without aliases.
See [binary contract](../../../tech/cli/cli-binary.md).

The C1–C6 arc (C0, C2, C3, C6 shipped) grows `vibe` into the one product CLI that embeds the
concerns and owns the capabilities that cut across them: task lifecycle
(`vibe task`, D51), global lessons, cross-repo visibility, and global blocks
([D52](../../../decisions/d52-one-product-four-concerns.md)). The repo registry,
task contracts, global-spec merge semantics, and degrade rules:
[tech-cli.md](../../../tech/cli.md).

Task workspaces ship first as `vibe task start|list|status|remove|archive`, with one folder, one worktree per repository and one flow cursor per task ([D54](../../../decisions/d54-task-workspaces-and-the-full-vibe-cli.md)). `vibe flow ...` is embedded beside `vibe spec ...`.
