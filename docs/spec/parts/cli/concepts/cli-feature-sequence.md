---
type: concept
updated: 2026-11-29
---

# v0.5 — the vibe CLI arc (queued; C0, C2, C3, C6 shipped)

The follow-on arc: one `vibe` CLI that embeds the concerns, plus the cross-tool capabilities no single tool can own — the task lifecycle (`vibe task`, [D51](../../../decisions/d51-the-task-is-the-work-unit.md)), global spec management, global blocks. Architecture: [tech-cli.md](../../../tech/cli.md). Decisions: D40–D43, D48 and D54 in [decisions](../../../decisions/README.md). The original full front-door release uses F22. The [product milestones](../../../concepts/product-milestones.md) pull the reference installer and task-specific prerequisites forward. `vibe task review` lands with the Flow runner ([#106](https://github.com/LennardZuendorf/vibe/issues/106)), not in C2. C0 was pulled ahead by D48. C2, C3 and C6 shipped as `vibe task` without C1 ([D54](../../../decisions/d54-task-workspaces-and-the-full-vibe-cli.md)). C4 still requires F16 and C5 still requires F14.

Approved [spec-projects-mcp](../../../tech/spec/spec-projects-mcp.md) is the sole
additional spec-only C1/F22 carve-out. It does not complete C1–C6 or F21/F22.

**Issue catalog.** #42 tracks this arc; C1–C6 are #43–#48, filed as its sub-issues (2026-09-26), all six on the `v0.5 — CLI front door` milestone; #42 itself carries none.

| Order | Feature | Deliverable | Test | Status | Starts when |
|---:|---|---|---|---|---|
| C0 | global-store | `crates/vibe`: `config init/import-mcp/status/sync/install/uninstall/doctor` and stable `hook session-start` over Claude, Codex, OpenCode, Factory ([D48](../../../decisions/d48-global-store-and-projection.md)) | Idempotent install; real-shaped preserve; fail-open hook; E2E gated (`VIBE_E2E=1`) | DONE | — |
| C1 | cli-core | `crates/vibe`: Flow and Steering embedded beside the delivered Spec, with no peer dispatch ([D52](../../../decisions/d52-one-product-four-concerns.md)); Flow is embedded and `vibe flow ...` passthrough shipped with C2 ([D54](../../../decisions/d54-task-workspaces-and-the-full-vibe-cli.md)); the `repos.json` registry is superseded by `workspaces.json` (D54); `space list`; `config doctor` registry checks | Module-boundary checks; registry floor test | NOT STARTED | F22 |
| C2 | task-lifecycle | `vibe task start/list/status/remove` (#44, #136, #137, #109): worktree per repo + isolated `.vibe/run/`; mid-flow remove refusal; registry entry dropped | Refusal discriminates vs naive removal; cursor isolation per worktree; fresh non-git target exits 1 with one line | DONE | — (C1 dependency dropped, D54) |
| C3 | task-bootstrap | Bootstrap on `task start` (#45): `.vibe/spec.json` root pointer, `vibe-flow init`, AGENTS.md blocks incl. merged lessons; staleness in `list` | Byte-parity of bootstrapped files vs `install.sh --local` on the same tree; bootstrap idempotent on re-run | DONE | — |
| C4 | global-lessons | Global library at `~/.config/vibe/spec/lessons.md`; `lessons-for` global source (repo wins on tag conflict); `space lessons edit/promote` | Merged-answer goldens (repo-only, global-only, conflict); promote drops repo-pattern prose; absence is clean, not warned | NOT STARTED | F16, C1 |
| C5 | space-blocks | `space blocks` list/edit global tier + pin a personal git source; sync via `vibe-instruct sync` | Pinned-source refuse-when-unpinned; offline sync path; no fetch code in `crates/vibe` (structural assertion) | NOT STARTED | F14, C1 |
| C6 | task-archive | `vibe task archive` (#48): uncommitted `features/<name>/` and task-spec residue moved to the main checkout, then remove; registry updates | Residue golden (before ≥1, after ==0, files ≥ floor); committed-edits-travel-by-merge control | DONE | — (C4 dependency dropped, #48) |

## Task workspaces (`vibe task`, [D54](../../../decisions/d54-task-workspaces-and-the-full-vibe-cli.md))

C2, C3 and C6 shipped together as `vibe task` on one branch (one PR, owner preference). Tech: [worktree lifecycle](../../../tech/cli/cli-worktree.md). Vision: [one command from task to PR](task-to-pr.md). Tracker #139.

| Issue | Deliverable | Status |
|---|---|---|
| #44 | `task list`/`remove`, registry, mid-flow refusal | DONE (this branch) |
| #45 | Bootstrap, AGENTS.md blocks, parity with `install.sh --local` | DONE (this branch) |
| #48 | `task archive` | DONE (this branch) |
| #105 | Per-user config commands proven from a main checkout and linked worktrees; `config doctor` misrouted-context check | DONE (this branch) |
| #109 | Partial-create recovery (`creating`, resumable `start`) | DONE (this branch) |
| #111 | Two-repo end-to-end run (`VIBE_E2E=1`) | DONE (this branch: scratch two-repo e2e; the manual run on real repos is still to be recorded) |
| #136 | `task start` with brief seeding | DONE (this branch) |
| #137 | `task status` | DONE (this branch) |
| #138 | Ship-gate PR raise and watch | OPEN |
| #106 | Resumable agent loop | OPEN |
| #46 rest | `space lessons promote\|edit` (the read side shipped in bootstrap) | OPEN |
| #47 | Global blocks | OPEN |
