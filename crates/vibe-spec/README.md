# vibe-spec

`vibe-spec` is the spec tool: root discovery, the layered validator, managed documents, feature and strategy operations, and a local MCP server.

## What it owns

- Spec root discovery and the spec-less mode marker (`root.rs`, `layered.rs`).
- `validate`: frontmatter, links, required sections, strictness and reachability (`validate.rs`, `check.rs`, `layered.rs`).
- Managed Markdown documents, revisions and transactions (`documents.rs`, `transaction.rs`).
- Feature and strategy operations, promotion, drift and merge scanning (`feature_ops.rs`, `promote.rs`, `drift.rs`, `scan_merges.rs`).
- Lessons, plan queries and trace output (`lessons.rs`, `query.rs`, `trace.rs`).
- The MCP stdio server, project registry and stored contexts (`mcp/`, `mcp.rs`, `registry.rs`, `context.rs`).
- Migration, reconciliation and OpenSpec import/export (`migrate.rs`, `reconcile.rs`, `openspec.rs`).

## Siblings

It depends on `vibe-core` only. `vibe` embeds it behind `vibe spec`; the `vibe-spec` binary is a thin argv/stdio adapter over the same library.
