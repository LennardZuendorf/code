---
type: tech
applies: ["crates/vibe/**", "crates/vibe-spec/**"]
updated: 2026-11-29
---

# Multi-repo task contract

A task ([D51](../decisions/d51-the-task-is-the-work-unit.md)) maps one unit of work
to one Git worktree per member repo. Repository and feature artifact ownership
remain explicit. Each member is a separate checkout with its own flow cursor,
project context and Git lifecycle. The file keeps its old name for link stability.

## Contracts

- Record task identity and each member's registered repo, canonical checkout,
  base and branch, selected feature context and creation state. Resolve members
  from explicit registry entries. Detect duplicate or mismatched members before
  mutating a destination.
- Keep each member's runtime state local. Reuse registered Spec context and its
  repo-first or global-first semantics. The selected backend and authority
  determine where feature documents live and where other members link to them;
  one member owns them.
- Derive aggregate status and ship readiness from the members' cursors and
  receipts. Store no second copy.
- Reuse existing config projection ownership and conflict handling. Resolve
  user-level store separately from worktree-local overrides and generated
  project files. Repeating bootstrap leaves already-correct state intact.
- Make create/resume recoverable after a partial failure. Verify current Git
  registration and filesystem ownership before removing anything. Preserve
  dirty, active or unowned checkouts and explain the refusal.
- Verify the ordered set of member identities and candidate revisions. A change
  in one member invalidates its verification and [independent review](flow-headless-review.md)
  and the aggregate ship result. Any per-member failure remains visible in the
  group result.
- Exercise two members, two simultaneous tasks, partial bootstrap, independent
  commits and a stale member candidate before dogfood acceptance.

## Open design

[#109](https://github.com/LennardZuendorf/vibe/issues/109) chooses the manifest
layout and primary feature ownership. Keep the
[single-repo lifecycle](cli/cli-worktree.md) and
[Spec storage constraints](spec/spec-projects-mcp.md) as inputs. The
[dogfood issue](https://github.com/LennardZuendorf/vibe/issues/111) records proof.

[Milestones](../concepts/product-milestones.md) · [Product requirements](../concepts/milestone-feature-workspaces.md)
