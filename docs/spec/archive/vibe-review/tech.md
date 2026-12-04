---
type: feature-tech
feature: vibe-review
sibling: product.md
parent: ../../tech.md
updated: 2026-11-29
---

# Feature: vibe-review — Architecture

The engine is `vibe-flow review`, a module in `crates/vibe-flow`. It reuses the crate's candidate digest, run-store helpers, lock and exit conventions, and adds no dependency: the crate's set is test-pinned to `clap`, `serde_json` and `vibe-core`. It spawns each reviewer and verifier as a headless host process, validates one JSON answer per agent, and writes a run store plus optional evidence. The `vibe review` front door only forwards to it (Open Question 1).

**Parent:** [../../tech.md](../../tech.md)
**Requirements:** [product.md](product.md)

---

## Files

```
crates/vibe-flow/src/cmd/review.rs      # clap args to Outcome: run | start | fetch
crates/vibe-flow/src/review/host.rs     # host profiles, capability set, headless argv, host inference
crates/vibe-flow/src/review/spawn.rs    # bounded child process: null stdin, piped stdout, deadline, kill
crates/vibe-flow/src/review/scratch.rs  # scratch copy at the candidate, digest self-check
crates/vibe-flow/src/review/brief.rs    # rubric, branch-point instructions, prior findings, data fencing
crates/vibe-flow/src/review/stage.rs    # S-1, S-2, S-3 drivers and outcomes
crates/vibe-flow/src/review/finding.rs  # model, stable ids, rubric, evidence check
crates/vibe-flow/src/review/verify.rs   # verifier fan-out, at most 4 at a time
crates/vibe-flow/src/review/gate.rs     # current, complete, clean to verdict and exit status
crates/vibe-flow/src/review/store.rs    # run store, status, fetch, per-run lock
crates/vibe-flow/src/review/settings.rs # global settings, tighten-only branch-point vibe.json
crates/vibe-flow/src/review/report.rs   # report.md, result JSON, evidence file
crates/vibe-flow/src/hook.rs            # existing: review-bound branch in evidence_receipt_check
flow/engine/commands/hook.mjs           # existing JS twin of the same branch
flow/hooks-fallback/stop-gate.sh        # existing bash twin, jq-free
contracts/review.schema.json            # result contract; fixtures in contracts/fixtures/review/
crates/vibe-flow/tests/review.rs        # integration tests with a fake host binary
```

Visibility widenings in existing files: `immutable`, `confined` and `locked` in `runtime.rs` become `pub(crate)`; `git_porcelain` in `hook.rs` likewise if a clean flag is needed; `FlowPaths` gains a `reviews_dir()` accessor beside the private `run_dir()`; `candidate.rs` gains `snapshot_tracked_untracked`, the same digest over `git ls-files --cached --others --exclude-standard`.

---

## Contract / API

```
vibe-flow review [--host <id>] [--base <ref>] [--worktree <path>]... [--feature <name>] [--record] [--continue]
vibe-flow review start <same options>        # prints {"run_id": "..."} and returns
vibe-flow review fetch <run_id> [--wait <s>] # status JSON; waits at most <s>, capped
```

Flag names are indicative; the plan fixes them. Exit status: 0 clean, 1 blocking, 2 usage, 3 incomplete. That is a new `review` context in `contracts/exit-codes.json` and in the pinned set in `contracts/run.mjs`. `cli.rs` maps every clap usage error to 1 (2 means BLOCK for hooks), so `review` parses its own arguments to answer 2.

Result file (`latest.json`, schema in `contracts/review.schema.json`, `x-vibe-compat` header required):

```
{ "v": 1, "run_id": "rev-<12 hex>-<n>", "host": "<id>",
  "candidate": { "digest": "git-object:...", "base": "<sha>" },
  "verdict": "passed" | "gaps_found" | "human_needed",
  "stages": [ { "id": "S-1"|"S-2"|"S-3", "outcome": "ran"|"could_not_run"|"skipped", "reason": null|"..." } ],
  "findings": [ { "id", "stage", "severity", "category", "pre_existing", "acknowledged",
                  "evidence": [ { "file", "line" } ],
                  "verdict": "confirmed"|"disputed"|"pending", "fix_prompt" } ],
  "settings_ignored": [ "..." ] }
```

Rejected findings stay out of `report.md` and are kept only in a `rejected` array of `latest.json`. Each agent answers with one JSON document on stdout. The engine validates it in Rust and, on failure, runs the agent once more with the errors and its first answer in the prompt; it does not rely on host session resume.

---

## Implementation Detail

**Candidate and scratch.** Record `candidate::snapshot(root)` before the run and again at close; `current` means they are equal. Each agent works in a scratch copy under the vibe state directory (`vibe_core::dirs`), not under `.vibe/run/flow`, which sits inside the builder's tree. The copy is `git worktree add --detach` at HEAD plus an overlay of modified and untracked, non-ignored files; ignored files are not copied and the result records `ignored_files_not_copied`. The engine compares `snapshot_tracked_untracked` of the live tree and of the scratch copy, and refuses with `could_not_run` ("scratch not reproducible") on a mismatch. The gate's `current` check keeps using the full live `snapshot`.

**Hosts.** `host.rs` keeps one profile per id in `flow/reference/host-surfaces.json` (`claude`, `opencode`, `codex`, `droid`); a test derives the id list from that file and asserts a floor. A profile holds the binary, headless argv builder, capability set and inference markers, plus a `verified_against` doc reference. The required capabilities are tool restriction, structured answer, turn limit and no auto-loaded instructions; a profile that cannot express one makes the run `could_not_run` naming it. Only `claude` has a known invocation in the repo (`claude -p ... </dev/null` in `spec/tests/pressure/run.sh`); the exact flag set is pinned from the CLI reference when the plan runs, and the other three profiles are pinned from their documentation and proven by a fake host binary. Inference order: `--host`, then the environment (`CLAUDECODE` for Claude Code, set in sessions but read nowhere in the repo today), then a usage refusal listing the ids. The `Harness` enum lives in the `vibe` crate and cannot be imported here.

**Spawn.** `std::process::Command` with stdin null, stdout read on a thread and a `try_wait` deadline loop that kills on expiry, as `orders::probe` does. The environment is an allowlist (`PATH`, `HOME`, host auth variables from the profile, `VIBE_*`), so GitHub and other tokens never reach an agent.

**Briefs.** Instructions come from `git show <merge-base>:<path>` for `AGENTS.md`, `CLAUDE.md` (same file under two names counts once), `REVIEW.md` and each parent folder of a changed file, each capped. Ticket, spec, comment and commit text is fenced as data after stripping HTML comments and invisible characters.

**Stages.** S-1 shells out to `vibe-spec feature <f> --json` and `vibe-spec plan --feature <f> --json`, because `vibe-flow` cannot import `vibe-spec`; the 500 ms budget of `orders::probe` is too short, so `spawn.rs` takes its own. S-2 runs one reviewer per worktree. S-3 runs only for two or more worktrees and reads the S-1 and S-2 reports. Verifiers start highest severity first, at most four at once.

**Gate.** `gate.rs` derives the verdict from current, complete and clean, and maps it to the exit status. A confirmed `must_fix` whose ticket or spec discloses it in full is `acknowledged` and does not block.

**Run store.** `.vibe/run/flow/reviews/<run_id>/` holds `status.json`, `stages/<id>.json`, `briefs/`, `latest.json` and `report.md`, written through the widened `immutable` and `confined`, with `status.json` via `vibe_core::fs::write_atomic`. The run id is `rev-` plus 12 hex of the candidate digest plus a sequence number; an unchanged candidate returns the existing run. A per-run `run.lock` (`vibe_core::lock`) guards the run. It does not use `runtime.lock`, which is non-blocking and would stall every cursor write for the length of a review. `start` spawns a detached child that runs the review with null stdio; `fetch --wait` polls `status.json` at 500 ms.

**Evidence and the Stop gate.** With `--record`, the engine writes `.vibe/run/flow/evidence/feature-<feature>.md` or `quick.md` last, after the run closes, with frontmatter `verdict`, `run` and `candidate`. It also writes `reviews/<run_id>/verdict.json`, one line `{"verdict":"...","candidate":"..."}`, so the bash twin can read it with `sed` and no `jq` (`latest.json` holds nested `verdict` fields). Today `evidence_receipt_check` in `hook.rs` only tests that the file exists and is newer than every changed path. The new branch runs only when the frontmatter has `run`: it reads `reviews/<run>/verdict.json`, and blocks unless the verdict is `passed` and the run's verdict and candidate equal the frontmatter's. Staleness stays the existing mtime rule, because a digest in the hook would break the engine's 150 ms budget. Fail-safe: `stop_hook_active` passes through (`hook.rs:441`), and an unreadable or absent `verdict.json` applies the existing rule instead of blocking. The branch lands in `hook.rs`, `hook.mjs` and `stop-gate.sh` together. The frozen oracles under `oracles/` stay untouched, and the divergence is pinned in `flow/engine/tests/parity.test.mjs` with new corpus classes: bound `passed`, bound `gaps_found`, forged binding, missing run, unreadable store. Adopted v2 cursors are blocked by `evidence::production_readiness`, which is hard-coded to refuse, so binding to v2 waits for #101.

**Settings.** Global settings are a `review` object in `<store>/store.json`: an additive change to `contracts/vibe-store.schema.json` with fixtures. `vibe-flow` reads it through `vibe_core::dirs` and `vibe_core::json`, because the store loader lives in the `vibe` crate. The repository part is the `review` key of `vibe.json` at `git show <merge-base>:vibe.json`, merged by a tighten-only function with one test per key. The JS reader in `flow/engine/content.mjs` must tolerate the new top-level key.

**Tests.** Rust integration tests in `crates/vibe-flow/tests/review.rs` drive a fake host script, named without a script extension, with stdin null and a hermetic environment that deletes variables rather than leaving them unset. Each guard asserts its own population, and each plants its defect: a reviewer that writes into the tree, a `vibe.json` that loosens a tier, a finding with no line, a candidate that changes after review. `review` has no JS oracle, so it is not a parity command, like `state task-result`. `contracts/run.mjs` needs the new schema's fixture floors (two valid, two invalid, an unknown-field case) and the exit-code pin. The umbrella `bash tests/run.sh` runs before any commit; the literals and skills lints may flag new prose.

---

## Open Questions

1. **Front door** — the flow's own orders already call `vibe-flow` (`vibe-flow state set`), so `vibe-flow review` works with no front door; `vibe review` is only the shorter name. Making it a real `vibe` subcommand needs either a new `vibe -> vibe-flow` Cargo edge (`cli-binary.md` approves only `vibe -> vibe-spec`) or a forwarder that execs `vibe-flow`. Recommendation: ship `vibe-flow review` first and add the forwarder as the last, optional plan unit.
2. **Host proof** — only `claude` is installed here. Recommendation: fake-host contract tests for all four, plus an opt-in live smoke leg per host that is installed.
3. **Model tiers** — reviewer `opus` and verifier `sonnet` name Claude tiers. Recommendation: profiles map a tier to a host flag where one exists and otherwise use the host default.
4. **Unbound evidence** — see the product open question. The gate's review branch cannot catch a verdict forged without a `run` key; a strict setting would, and needs its own design.
