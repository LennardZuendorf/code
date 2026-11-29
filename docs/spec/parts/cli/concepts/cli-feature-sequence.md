---
type: concept
updated: 2026-11-29
---

# v0.5 — the vibe CLI arc (queued; C0, C2, C3, C6 shipped)

The follow-on arc: one `vibe` CLI front door over the three tools, plus the cross-tool capabilities no single tool can own — worktree lifecycle, global spec management, global blocks. Architecture: [tech-cli.md](../../../tech/cli.md). Decisions: D40–D43, D48 and D49 in [decisions](../../../decisions/README.md). Nothing starts before F22 is DONE, except C0, which D48 pulled ahead, and C2, C3 and C6, which D49 shipped as `vibe task` without C1; C4 additionally waits on F16, C5 on F14.

Approved [spec-projects-mcp](../../../tech/spec/spec-projects-mcp.md) is the sole
additional spec-only C1/F22 carve-out. It does not complete C1–C6 or F21/F22.

**Issue catalog.** #42 tracks this arc; C1–C6 are #43–#48, filed as its sub-issues (2026-09-26), all six on the `v0.5 — CLI front door` milestone; #42 itself carries none.

| Order | Feature | Deliverable | Test | Status | Starts when |
|---:|---|---|---|---|---|
| C0 | global-store | `crates/vibe` store, projection and install: `store`, `sync`, `hook session-start`, `install`, `uninstall`, `store status`, `doctor` over Claude, Codex, OpenCode, Factory ([D48](../../../decisions/d48-global-store-and-projection.md)) | Idempotent install; real-shaped preserve; fail-open hook; E2E gated (`VIBE_E2E=1`) | DONE | — |
| C1 | cli-core | `crates/vibe`: `spec\|flow\|instruct` dispatch via the shim's discovery tiers; `space list`; `doctor` peer checks (the `repos.json` registry is superseded by `workspaces.json`, [D49](../../../decisions/d49-task-workspaces-and-the-full-vibe-cli.md); `vibe flow ...` passthrough shipped with C2) | Dispatch matrix with each tier's env deleted (both legs); missing-peer advice lines; registry floor test | NOT STARTED | F22 |
| C2 | worktree-lifecycle | `vibe task start/list/status/remove` (#44, #136, #137, #109): worktree per repo + isolated `.vibe/run/`; mid-flow remove refusal; registry entry dropped | Refusal discriminates vs naive removal; cursor isolation per worktree; fresh non-git target exits 1 with one line | DONE | — (C1 dependency dropped, D49) |
| C3 | worktree-bootstrap | Bootstrap on `task start` (#45): `.vibe/spec.json` root pointer, `vibe-flow init`, AGENTS.md blocks incl. merged lessons; staleness in `list` | Byte-parity of bootstrapped files vs `install.sh --local` on the same tree; bootstrap idempotent on re-run | DONE | — |
| C4 | global-lessons | Global library at `~/.config/vibe/spec/lessons.md`; `lessons-for` global source (repo wins on tag conflict); `space lessons edit/promote` | Merged-answer goldens (repo-only, global-only, conflict); promote drops repo-pattern prose; absence is clean, not warned | NOT STARTED | F16, C1 |
| C5 | space-blocks | `space blocks` list/edit global tier + pin a personal git source; sync via `vibe-instruct sync` | Pinned-source refuse-when-unpinned; offline sync path; no fetch code in `crates/vibe` (structural assertion) | NOT STARTED | F14, C1 |
| C6 | worktree-archive | `vibe task archive` (#48): uncommitted `features/<name>/` and task-spec residue moved to the main checkout, then remove; registry updates | Residue golden (before ≥1, after ==0, files ≥ floor); committed-edits-travel-by-merge control | DONE | — (C4 dependency dropped, #48) |

## Task workspaces (`vibe task`, [D49](../../../decisions/d49-task-workspaces-and-the-full-vibe-cli.md))

C2, C3 and C6 shipped together as `vibe task` on one branch (one PR, owner preference). Tech: [worktree lifecycle](../../../tech/cli/cli-worktree.md). Vision: [one command from task to PR](task-to-pr.md). Tracker #139.

| Issue | Deliverable | Status |
|---|---|---|
| #44 | `task list`/`remove`, registry, mid-flow refusal | DONE (this branch) |
| #45 | Bootstrap, AGENTS.md blocks, parity with `install.sh --local` | DONE (this branch) |
| #48 | `task archive` | DONE (this branch) |
| #105 | Per-user config commands proven from a main checkout and linked worktrees; `doctor` misrouted-context check | DONE (this branch) |
| #109 | Partial-create recovery (`creating`, resumable `start`) | DONE (this branch) |
| #111 | Two-repo end-to-end run (`VIBE_E2E=1`) | DONE (this branch: scratch two-repo e2e; the manual run on real repos is still to be recorded) |
| #136 | `task start` with brief seeding | DONE (this branch) |
| #137 | `task status` | DONE (this branch) |
| #138 | Ship-gate PR raise and watch | OPEN |
| #106 | Resumable agent loop | OPEN |
| #46 rest | `space lessons promote\|edit` (the read side shipped in bootstrap) | OPEN |
| #47 | Global blocks | OPEN |
