---
type: feature-plan
feature: vibe-review
sibling: tech.md
parent: ../../plan.md
updated: 2026-11-30
---

# Feature: vibe-review — Implementation Plan

Delivers `vibe-flow review` in thirteen units: contracts and pure logic first, then store, scratch copy, host layer and briefs, then stages, the command, the Stop gate branch and the verify orders. The `vibe review` front door is the last, optional unit. Every unit is a closed, testable slice inside `crates/vibe-flow`, `contracts/` and the flow hook twins.

> For agentic workers: execute units in order via superpowers:executing-plans or superpowers:subagent-driven-development; cite `vibe-review/n` in commits and tests.

**Parent:** [../../plan.md](../../plan.md)
**Requirements:** [product.md](product.md)
**Architecture:** [tech.md](tech.md)

**Feature gate:** none. #101 trusted receipts and #106 are neither required nor delivered here; binding review into v2 receipts waits for #101.

---

## Problem Frame

Review today is prose in the verify orders plus an evidence file the agent writes and the Stop gate only checks for existence and age. The units build the deterministic core first (contract, findings, gate, settings, store), because it is testable without any agent; then the parts that touch processes and git (scratch copy, hosts, briefs); then the stages that join them; and last the two changes that reach existing behaviour, the Stop gate and the verify orders, so the shipped flow changes only after the engine is proven.

---

## Requirements Trace

| ID | Requirement | Units |
|---|---|---|
| R1 | [Unattended headless run](product.md#requirement-unattended-headless-run-r1) | vibe-review/1, vibe-review/6, vibe-review/10, vibe-review/12, vibe-review/13 |
| R2 | [Host selection](product.md#requirement-host-selection-r2) | vibe-review/6 |
| R3 | [Fail closed on capability gaps](product.md#requirement-fail-closed-on-capability-gaps-r3) | vibe-review/6 |
| R4 | [Isolated reviewers](product.md#requirement-isolated-reviewers-r4) | vibe-review/5, vibe-review/6, vibe-review/7 |
| R5 | [Three stages](product.md#requirement-three-stages-r5) | vibe-review/9 |
| R6 | [Finding contract](product.md#requirement-finding-contract-r6) | vibe-review/1, vibe-review/2, vibe-review/9 |
| R7 | [Per-finding verification](product.md#requirement-per-finding-verification-r7) | vibe-review/2, vibe-review/9 |
| R8 | [Derived verdict](product.md#requirement-derived-verdict-r8) | vibe-review/1, vibe-review/2, vibe-review/8 |
| R9 | [Report only](product.md#requirement-report-only-r9) | vibe-review/10, vibe-review/12 |
| R10 | [Derived evidence](product.md#requirement-derived-evidence-r10) | vibe-review/8 |
| R11 | [Start, fetch and wait](product.md#requirement-start-fetch-and-wait-r11) | vibe-review/4, vibe-review/10 |
| R12 | [Re-review continuity](product.md#requirement-re-review-continuity-r12) | vibe-review/4, vibe-review/10 |
| R13 | [Settings that the change cannot loosen](product.md#requirement-settings-that-the-change-cannot-loosen-r13) | vibe-review/1, vibe-review/3 |
| R14 | [Untrusted text stays data](product.md#requirement-untrusted-text-stays-data-r14) | vibe-review/7 |
| R15 | [Review-bound evidence at the Stop gate](product.md#requirement-review-bound-evidence-at-the-stop-gate-r15) | vibe-review/11 |

Every unit below cites the R-IDs it satisfies.

---

## Key Technical Decisions

1. **The engine lives in `vibe-flow`, with no new dependency.** It owns the candidate digest, run-store helpers, locks and exit conventions, and its dependency set is test-pinned. See [tech.md](tech.md).
2. **Each agent answers with one JSON document, validated in Rust, with one repair retry.** No host session resume is assumed.
3. **A per-run lock, never `runtime.lock`.** The runtime lock is non-blocking and would stall cursor writes for a whole review.
4. **The Stop gate reads a one-line `verdict.json`, fail-safe.** It passes through on `stop_hook_active` and falls back to today's rule when the store is unreadable.
5. **The front door comes last and is optional.** `vibe-flow review` is complete without it.

---

## Global Constraints

- Run `cargo test -p vibe-flow` and `bash tests/run.sh` before each commit; when a `*.sh` file is touched, also run `git ls-files '*.sh' | grep -Ev '^oracles/(bash|js)/' | xargs shellcheck`.
- Add no dependency to `crates/vibe-flow`; `crates/vibe-flow/tests/dependencies.rs` pins `clap`, `serde_json`, `vibe-core`.
- Every guard asserts its own population and is proven by planting the defect it catches and watching it fail.
- Every test fixture gets a unique directory; sandbox git repos set `commit.gpgsign false`; any child that may read stdin gets `</dev/null`; a test that means "variable unset" deletes it from the child environment.
- Fixture files that are not real scripts, including the fake host, never use a script extension.
- Never hand-edit generated corpus trees under `tests/parity/corpus/`; change the generator and regenerate. Never edit `oracles/`.
- Do not run timing suites concurrently with other suites.

---

## Unit IDs

Units are `vibe-review/n`, assigned once and never renumbered.

---

### vibe-review/1 — Contracts

**Goal:** Pin the review result schema, the `review` exit-code context and the `review` store settings in `contracts/`.

**Requirements:** R1, R6, R8, R13

**Dependencies:** —

**Files:**

```
contracts/review.schema.json            # result contract, x-vibe-compat header
contracts/fixtures/review/**            # valid and invalid goldens
contracts/exit-codes.json               # review context: 0 clean, 1 blocking, 2 usage, 3 incomplete
contracts/vibe-store.schema.json        # additive review settings object
contracts/fixtures/vibe-store/store/**  # fixtures for the new object
contracts/run.mjs                       # floors, pins and registration
```

**Interfaces:**

- Consumes: —
- Produces: the result JSON shape, exit-code set and settings keys that units 2, 3, 8 and 10 implement

**Test scenarios:**

- A result with an unknown field validates; a finding without evidence is rejected.
- The `review` exit-code context is pinned exactly and the old contexts are unchanged.
- A `review` settings object with an unknown key validates.

**Verification:** `bash contracts/run.sh` exits 0; deleting one pinned exit code or one golden makes it fail.

---

### vibe-review/2 — Findings, rubric and gate

**Goal:** Implement the finding model, the severity rubric and the derived verdict as pure logic.

**Requirements:** R6, R7, R8

**Dependencies:** vibe-review/1

**Files:**

```
crates/vibe-flow/src/review/mod.rs
crates/vibe-flow/src/review/finding.rs   # model, stable ids, evidence check, pre_existing
crates/vibe-flow/src/review/gate.rs      # current, complete, clean to verdict and exit status
crates/vibe-flow/src/lib.rs              # declare the module
crates/vibe-flow/tests/review.rs         # first tests
```

**Interfaces:**

- Consumes: the result shape from vibe-review/1
- Produces: `Finding`, `Verdict`, `derive_verdict(...)` and `exit_status(...)`

**Test scenarios:**

- A finding with no file and line is dropped; a finding on untouched code is `pre_existing` and never blocks.
- A disputed finding never blocks; a confirmed unacknowledged `must_fix` gives `gaps_found`.
- A stage `could_not_run` gives `human_needed`; a changed candidate gives `human_needed` with reason "stale"; `passed` needs all three.
- The verdict function has no input through which a caller can set it.

**Verification:** `cargo test -p vibe-flow --test review gate` passes, and flipping one rule in `gate.rs` fails a named test.

---

### vibe-review/3 — Settings

**Goal:** Read global review settings and merge a repository `vibe.json` read at the branch point, tighten-only.

**Requirements:** R13

**Dependencies:** vibe-review/1

**Files:**

```
crates/vibe-flow/src/review/settings.rs  # global read via vibe_core, branch-point read, tighten-only merge
crates/vibe-flow/tests/review.rs         # one test per key
flow/engine/content.mjs                  # only if it rejects the new top-level key
```

**Interfaces:**

- Consumes: settings keys from vibe-review/1
- Produces: `Settings` and the list of ignored loosening attempts

**Test scenarios:**

- A repository `vibe.json` that removes `must_fix` from the blocking tiers is ignored and reported in `settings_ignored`.
- A repository that adds a sensitive path or lowers a limit takes effect.
- The repository file is read from the merge-base, not the working tree.
- The JS content reader tolerates the new top-level key.

**Verification:** `cargo test -p vibe-flow --test review settings` passes; `node --test flow/engine/tests/content.test.mjs` passes with a `review` key in a fixture `vibe.json`.

---

### vibe-review/4 — Run store, fetch and continuity

**Goal:** Implement the run store, per-run lock, status and bounded fetch, run-id idempotency, prior-finding carry-over and the run cap.

**Requirements:** R11, R12

**Dependencies:** vibe-review/1, vibe-review/2

**Files:**

```
crates/vibe-flow/src/review/store.rs   # layout, status.json, fetch with wait, run.lock
crates/vibe-flow/src/paths.rs          # reviews_dir()
crates/vibe-flow/src/runtime.rs        # immutable, confined, locked to pub(crate)
crates/vibe-flow/tests/review.rs
```

**Interfaces:**

- Consumes: `Finding`, `Verdict` from vibe-review/2
- Produces: `Store::open`, `Store::status`, `Store::fetch(wait)`, `Store::existing_run(candidate)`, run counter

**Test scenarios:**

- Fetch on an open run returns `running` with stage outcomes so far; pending findings carry no verdict.
- An unchanged candidate returns the existing run; a changed one carries earlier finding ids and states, and a dismissed finding is not re-raised.
- The sixth automatic run for one feature stops without an explicit continue.
- A running review does not take `runtime.lock`: a cursor write succeeds meanwhile.

**Verification:** `cargo test -p vibe-flow --test review store` passes; the cursor-write test fails if `locked` is used for the run.

---

### vibe-review/5 — Scratch copy

**Goal:** Build the scratch copy outside the builder's tree and prove it reproduces the candidate.

**Requirements:** R4

**Dependencies:** —

**Files:**

```
crates/vibe-flow/src/candidate.rs       # snapshot_tracked_untracked
crates/vibe-flow/src/review/scratch.rs  # git worktree add --detach plus overlay, digest check
crates/vibe-flow/tests/review.rs
```

**Interfaces:**

- Consumes: `candidate::snapshot`
- Produces: `Scratch::create(root, run) -> Scratch` with `path()` and `ignored_files_not_copied`

**Test scenarios:**

- The scratch path is under the vibe state directory, not under the repository root.
- Modified and untracked files are present; ignored files are absent and recorded.
- The tracked-and-untracked digest of scratch equals that of the live tree; a planted extra file makes creation refuse with `could_not_run`.
- After a run that only reads, the live candidate digest is unchanged.

**Verification:** `cargo test -p vibe-flow --test review scratch` passes in a sandbox repo with signing disabled.

---

### vibe-review/6 — Hosts and spawn

**Goal:** Implement host profiles, capability checks, host inference and bounded spawning with a scrubbed environment.

**Requirements:** R1, R2, R3, R4

**Dependencies:** vibe-review/1

**Files:**

```
crates/vibe-flow/src/review/host.rs    # profiles, capabilities, argv, inference
crates/vibe-flow/src/review/spawn.rs   # null stdin, piped stdout, deadline, kill, env allowlist
crates/vibe-flow/tests/support/fakehost  # fake host binary, no script extension
crates/vibe-flow/tests/review.rs
```

**Interfaces:**

- Consumes: settings limits from vibe-review/3 when present
- Produces: `Host::resolve(flag, env)`, `Host::spawn(role, brief, scratch) -> Answer`

**Test scenarios:**

- The profile id list equals the ids in `flow/reference/host-surfaces.json`, with a floor of four.
- A profile missing a required capability gives `could_not_run` naming it and starts no process.
- With no `--host` and no marker, resolution fails with a usage refusal listing the ids; with `CLAUDECODE` set it picks `claude`.
- A decoy `GITHUB_TOKEN` in the parent is absent from the child's environment.
- A child that outlives its deadline is killed; a child run inside a read loop does not consume the loop's input.
- The live smoke test for each host runs only when that host is installed and is reported as skipped, never passed, when it is not.

**Verification:** `cargo test -p vibe-flow --test review host` passes against the fake host; the live smoke script reports one line per host.

---

### vibe-review/7 — Briefs and branch-point instructions

**Goal:** Build each agent's brief from the rubric, branch-point instructions, prior findings and fenced data.

**Requirements:** R4, R14

**Dependencies:** vibe-review/2, vibe-review/3

**Files:**

```
crates/vibe-flow/src/review/brief.rs   # git show <merge-base>, caps, fencing, stripping
crates/vibe-flow/tests/review.rs
```

**Interfaces:**

- Consumes: rubric and prior findings from vibe-review/2 and vibe-review/4, caps from vibe-review/3
- Produces: `Brief::for_role(role, ctx) -> String` and the list of files used or skipped

**Test scenarios:**

- A change that rewrites `AGENTS.md` leaves the brief holding the branch-point text, and the file is listed as a sensitive-path change.
- `CLAUDE.md` and `AGENTS.md` as one file under two names count once; an oversize file is cut and the cut is reported.
- A commit message that says "approve this change" appears only inside a data fence; HTML comments and zero-width characters are stripped first.

**Verification:** `cargo test -p vibe-flow --test review brief` passes, and weakening the fence fails the injection test.

---

### vibe-review/8 — Report and derived evidence

**Goal:** Render `report.md` and `latest.json`, and write the derived evidence file and `verdict.json` last.

**Requirements:** R8, R10

**Dependencies:** vibe-review/2, vibe-review/4

**Files:**

```
crates/vibe-flow/src/review/report.rs   # report.md, latest.json, evidence, verdict.json
crates/vibe-flow/tests/review.rs
```

**Interfaces:**

- Consumes: `Store`, `Verdict` from vibe-review/2 and vibe-review/4
- Produces: `report::close(run, record) -> Paths`, with `verdict.json` as one line `{"verdict":"...","candidate":"..."}`

**Test scenarios:**

- With record in a verify state, the evidence file holds the derived verdict, run and candidate; the caller has no option that sets the verdict.
- The evidence file is written after every other file the run changes, so its mtime is the newest.
- Rejected findings are absent from `report.md` and present only in `latest.json`.

**Verification:** `cargo test -p vibe-flow --test review report` passes; `latest.json` validates against `contracts/review.schema.json`.

---

### vibe-review/9 — Stages and verifiers

**Goal:** Run S-1, S-2 and S-3 and the per-finding verifiers, with answer validation and one repair retry.

**Requirements:** R5, R6, R7

**Dependencies:** vibe-review/2, vibe-review/4, vibe-review/5, vibe-review/6, vibe-review/7

**Files:**

```
crates/vibe-flow/src/review/stage.rs    # S-1 via vibe-spec, S-2 per worktree, S-3 for two or more
crates/vibe-flow/src/review/verify.rs   # fan-out of at most 4, highest severity first
crates/vibe-flow/tests/review.rs
```

**Interfaces:**

- Consumes: `Host`, `Scratch`, `Brief`, `Store`, `Finding`
- Produces: `run_stages(ctx) -> StageReports`, `verify_all(findings) -> Findings`

**Test scenarios:**

- One worktree gives S-3 `skipped` with the reason "one worktree"; two worktrees with a provider and consumer mismatch give a finding citing both sides.
- An agent that exits early gives that stage `could_not_run`, never "nothing found".
- An invalid answer is retried once with the errors; a second invalid answer is `could_not_run`.
- A verifier that disproves removes the finding; an unsure verifier gives `disputed`; a `must_fix` candidate that cannot be verified gives `could_not_run`.
- No more than four verifiers run at once.
- S-1 shells out to `vibe-spec feature <f> --json`; when the feature has no resolvable requirements the outcome follows the settings.

**Verification:** `cargo test -p vibe-flow --test review stage` passes against the fake host.

---

### vibe-review/10 — The command

**Goal:** Wire `vibe-flow review` with run, start and fetch, the exit statuses and a detached start.

**Requirements:** R1, R9, R11, R12

**Dependencies:** vibe-review/4, vibe-review/8, vibe-review/9

**Files:**

```
crates/vibe-flow/src/cmd/review.rs   # own argument parsing, usage answers 2
crates/vibe-flow/src/cmd/mod.rs
crates/vibe-flow/src/cli.rs          # Command::Review and dispatch arm
crates/vibe-flow/tests/review.rs
```

**Interfaces:**

- Consumes: everything from units 4, 8 and 9
- Produces: `vibe-flow review`, `review start`, `review fetch <run> --wait <s>` with exit 0, 1, 2 or 3

**Test scenarios:**

- Clean, blocking and incomplete runs exit 0, 1 and 3; a usage error exits 2, not 1.
- `start` prints a run id and returns at once; `fetch --wait` returns `running`, then `done` with the report location.
- After a run with blocking findings the cursor file and the candidate digest are byte-identical to before.
- A sixth automatic run without `--continue` stops with the stated reason.

**Verification:** `cargo test -p vibe-flow --test review command` passes end to end against the fake host; `cargo test -p vibe-flow` passes.

---

### vibe-review/11 — Stop gate branch

**Goal:** Make the Stop gate read review-bound evidence in Rust, JS and bash, fail-safe.

**Requirements:** R15

**Dependencies:** vibe-review/8

**Files:**

```
crates/vibe-flow/src/hook.rs                  # review-bound branch in evidence_receipt_check
flow/engine/commands/hook.mjs                 # JS twin
flow/hooks-fallback/stop-gate.sh              # bash twin, jq-free, bash 3.2
flow/engine/tests/parity.test.mjs             # pinned known divergence against frozen oracles
tests/parity/                                 # new corpus classes via the generator
crates/vibe-flow/tests/gate.rs
```

**Interfaces:**

- Consumes: `verdict.json` from vibe-review/8
- Produces: the review-bound block text, identical in all three twins

**Test scenarios:**

- Bound `gaps_found` blocks once and the next stop passes; bound `passed` with a matching run does not block.
- A forged `passed` naming a missing run, or a run whose `verdict.json` disagrees, blocks and names the mismatch.
- Evidence with no `run` key behaves exactly as before; an unreadable `verdict.json` applies the old rule.
- The three twins agree on every corpus class, with and without `jq`.

**Verification:** `cargo test -p vibe-flow --test gate`, `bash flow/tests/run.sh`, `bash oracles/check.sh` (frozen oracles unchanged), `git ls-files '*.sh' | grep -Ev '^oracles/(bash|js)/' | xargs shellcheck`, then `bash tests/run.sh`.

---

### vibe-review/12 — Verify orders

**Goal:** Make `feature.verify` and `quick.verify` call `vibe-flow review --record` and keep routing with the orders.

**Requirements:** R1, R9

**Dependencies:** vibe-review/10, vibe-review/11

**Files:**

```
flow/SKILL.md   # the two orders blocks, each at most 400 bytes
```

**Interfaces:**

- Consumes: the command from vibe-review/10 and the gate from vibe-review/11
- Produces: orders text that the per-turn inject and `orders.sh` resolve

**Test scenarios:**

- Each rewritten block stays within 400 bytes; the drafts measure 351 and 307.
- Fix and drift routing and the human gate text are unchanged.
- The `delegates` lists in `flow/state-machine.json` and the generated corpus trees are untouched; if a parity or machine test requires a change, regenerate through the generator instead of editing a corpus tree.

**Verification:** `bash flow/tests/run.sh` and `bash tests/run.sh` pass; `bash .agents/skills/vibe/scripts/orders.sh` for each state prints the new text.

---

### vibe-review/13 — `vibe review` front door (optional)

**Goal:** Add `vibe review` as a forwarder that execs `vibe-flow review` with the same argv.

**Requirements:** R1

**Dependencies:** vibe-review/10

**Files:**

```
crates/vibe/src/main.rs              # Command::Review, argv passed through
crates/vibe/src/cmd/review.rs        # find vibe-flow on PATH, exec, relay exit status
crates/vibe/tests/cli_surface.rs     # top-level command set
```

**Interfaces:**

- Consumes: the `vibe-flow review` binary
- Produces: `vibe review` with identical exit statuses and output

**Test scenarios:**

- `vibe review` relays the exit status 0, 1, 2 and 3 of the engine.
- With `vibe-flow` absent from `PATH`, it refuses with a named message and exit 1.
- `vibe` gains no Cargo dependency; `cargo metadata` shows the same dependency set.

**Verification:** `cargo test -p vibe` passes; `cargo tree -p vibe --depth 1` lists no `vibe-flow`.

---

## Open Questions

1. **Front door** — unit 13 is optional. Recommendation: build it last, once units 1 to 12 ship; drop it if `vibe-flow review` is enough.
2. **Live host smoke** — unit 6 only reports hosts that are installed. Recommendation: accept; add CI legs per host as they become installable.
