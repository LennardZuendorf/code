---
type: tech
applies: ["crates/vibe-flow/src/review/**", "crates/vibe-flow/src/cmd/review.rs", "crates/vibe-flow/src/hook.rs", "contracts/review.schema.json", "contracts/exit-codes.json", "flow/engine/commands/hook.mjs", "flow/hooks-fallback/stop-gate.sh"]
updated: 2026-12-04
---
# Independent review (`vibe-flow review`)
Parent: [tech](../tech.md). Related: [trusted verification receipts](flow-trusted-verification.md).

## Commands and exit codes
- `vibe-flow review [--host <id>] [--base <ref>] [--worktree <path>]... [--feature <name>] [--record] [--continue]` runs to the end. `start` prints the run id and returns; `fetch <run> --wait <s>` polls `status.json` (wait capped at 120 s); `dismiss <finding_id>... [--feature <f>]` stops a finding being raised again.
- `vibe review <args>` is the optional front door: it execs `vibe-flow review <args>` unchanged (sibling of `vibe`, else `PATH`) and relays the exit code; `vibe-flow` absent gives exit 1. See [the vibe binary](cli/cli-binary.md).
- It never moves the cursor and never writes source. The cursor only defaults `--feature` and picks the `--record` target.
- Exit 0 clean, 1 blocking, 2 usage, 3 incomplete. `review` parses its own arguments because `cli.rs` maps clap errors to 1. Pinned in the `review` context of `contracts/exit-codes.json` and `review/mod.rs`; the result shape is `contracts/review.schema.json`.

## Run store
`.vibe/run/flow/reviews/<run>/`: `status.json`, `stages/`, `latest.json`, `report.md`, `verdict.json` (every closed run) and `run.lock`; per-feature `dismissed-<feature>.json` sits beside the runs. Run ids are `rev-<12 hex of candidate>-<n>`. `run.lock` is per run, never the runtime lock.
- Reuse: a new request returns an existing run only when it is running, or done with `passed` or `gaps_found`, on the same candidate, base, host and feature. A `human_needed`, failed or stalled run is never reused, and a done run is not reused once a finding of its feature was dismissed after it finished (the answer says `reused run` and points to `--continue`). `--continue` always starts a fresh run and is exempt from the per-feature cap on automatic runs (`runs_per_feature`, default 5).

## Isolation
- Each agent works in a scratch copy under the vibe state directory, never in the builder's tree: `git worktree add --detach` at HEAD plus an overlay of modified and untracked, non-ignored files. A mismatch of the tracked-and-untracked digest refuses the run.
- The candidate digest skips nested Git repositories, `.vibe/run/flow` and `target`. `current` compares the digest before and after the run.
- Instructions (`AGENTS.md`, `CLAUDE.md`, `GEMINI.md`, `REVIEW.md`, capped) are read with `git show` at the branch point, not from the change. The diff is shown verbatim, in a data fence. Prompts go on stdin.
- The child gets an allowlisted environment: `PATH`, `HOME`, the host's auth variables, `VIBE_*`; `GITHUB_*` and `GH_*` never cross. Confinement is procedural: tool restriction and the scratch copy, no OS sandbox.

## Hosts
Profiles for `claude`, `opencode`, `codex`, `droid` live in `review/host.rs`. Only `claude` claims capabilities (tool restriction, structured answer, turn limit, no auto-loaded instructions). A host missing one is `could_not_run`, naming it. Inference order: `--host`, host environment marker, usage error listing the ids.

## Stages, findings, verdict
- S-1 checks requirements (through `vibe-spec`), S-2 reviews each worktree, S-3 checks shared contracts across two or more worktrees; S-3 may be skipped only for one worktree, S-1 when no feature is given (reason `no feature`) or, for unresolvable requirements, when settings allow.
- Each finding gets a fresh verifier (at most 4 at once, highest severity first): `confirmed`, `disputed` or rejected. Rejected findings leave the report. A finding no verifier judged is `disputed` and its stage cannot count as run.
- `review/gate.rs` derives the verdict; no caller supplies one. Stale (`current` false) gives `human_needed`; a confirmed, non-pre-existing, unacknowledged finding in a blocking tier gives `gaps_found`; otherwise an incomplete stage, a pending finding or a human-check requirement gives `human_needed`; else `passed`.
- Settings: global `review` object in `<store>/store.json`, then the `review` key of `vibe.json` read at the branch point, which may only tighten; loosening is ignored and listed in `settings_ignored`.

## Evidence and the Stop gate
Every closed run writes `verdict.json` (one line `{"verdict","candidate"}`). `--record` adds `evidence/feature-<feature>.md` or `quick.md` last, with frontmatter `verdict`, `run`, `candidate`, which binds to that `verdict.json`. `review_binding_check` in `hook.rs`, `hook.mjs` and `stop-gate.sh` runs after the existing receipt-exists-and-newer rule. Staleness stays that mtime rule.
- No `run:` key: the receipt rule alone. Unbound evidence is not caught.
- Blocks: invalid run id; `verdict.json` absent; not the one-line record; verdict or candidate differs from the frontmatter; verdict is not `passed`.
- An OS read error on the store warns and applies the receipt rule only.
- v2 adopted cursors: `evidence::production_readiness` always refuses, so a bound `passed` review does not unblock them. [#101](https://github.com/LennardZuendorf/vibe/issues/101) must land first.
- The verify orders in `flow/SKILL.md` call `vibe-flow review --record`, with `review start` and `review fetch <run> --wait 60` for long runs.
