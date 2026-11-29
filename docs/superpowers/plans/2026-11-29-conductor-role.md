# conductor-role Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give the root agent an explicit conductor role: doctrine line, closed self-execute escape hatch, `accept:` clauses in every order, a shared conduct rubric on the edge channel, `status` and `dispatch` verbs, a guard verdict for root writes in `feature.impl` (gated on spike S1), and a `SubagentStop` event line.

**Architecture:** Four independently shippable steps in the design's rollout order. Orders stay authored once in `flow/SKILL.md`; everything else is data (`flow/content/**`, `flow/content/policy.json`) or a thin engine verb. The injected level channel is not touched, and a test pins it byte-identical before any prose changes.

**Tech Stack:** Markdown + JSON (flow content), bash 3.2+ (`set -euo pipefail`, shellcheck-clean), Node >=18 (`flow/engine`, suite `node flow/engine/tests/run.mjs`), Rust (`crates/vibe-flow`, `cargo test -p vibe-flow`).

**Spec:** `docs/superpowers/specs/2026-11-29-conductor-role-design.md`

## Global Constraints

- Commits: Conventional Commits, imperative, lowercase, <=50-char subject, scope `flow`. Cite the task ID (for example `Task 1.2`) in the commit or the test name.
- Every `<!-- vibe:orders:* -->` block <=400 bytes (`flow/tests/run.sh`, "all orders blocks stay within 400 bytes"). The word `confirm` appears only in gate orders ("confirm appears only in gate orders"). Every `vibe-flow state set` target stays a legal `next`.
- Level channel `user-prompt.level` stays byte-identical (Task 1.1 adds the pin; it must pass before and after every step).
- Orders are authored once, in `flow/SKILL.md`. `state-machine.json` keeps `inject: null` for skill-owning states. Only `<feature>` interpolates.
- Doctrine delta <=4 lines (`vibe:doctrine` block is 7 lines today, 679 bytes).
- Never restate in always-on prose what a hook enforces; the D4 text lives in the guard verdict only.
- Bash: `set -euo pipefail`, shellcheck-clean, deterministic, idempotent, graceful-degrade (warn, never hard-fail). Run the CI shellcheck command on every tracked `*.sh` touched.
- `flow.json` does not exist; never create or read it. Never hand-edit the cursor; never run `set-state.sh` from a task other than as a test fixture inside a sandbox.
- Never run timing suites (`bash tests/run.sh`, `node flow/engine/tests/run.mjs`) concurrently with each other or with `cargo` builds.
- Mirrors of `flow/SKILL.md` and `flow/**`: `.agents/skills/vibe` and `.claude/skills/vibe` and `plugin/skills/vibe` are symlinks to `flow/` (edit `flow/` only). `plugins/vibe/skills/vibe/` and `factory-plugin/skills/vibe/` are materialized tracked copies: regenerate with `bash build-plugin.sh`, verify with `bash build-plugin.sh --check`. Never edit those copies by hand.
- Frozen oracles: `oracles/js/*` mirrors `flow/engine/*` and `oracles/bash/*` mirrors tracked scripts. Never edit `oracles/`. A reviewed live change to a mirrored file needs a row in `tests/oracles/accepted-divergences.tsv` (path, frozen sha256, live sha256, reason; both hashes must match current bytes). `oracles/js/cli.mjs` is byte-fresh today, so editing `flow/engine/cli.mjs` needs a row (Task 2.3).
- Scratch files go in `.superpowers/conductor-role/` (gitignored), never `/tmp`.
- Write surface per the cursor: `src/**`, `tests/**` and the engine/content paths below during `feature.impl`; `docs/superpowers/**` and `docs/spec/**` are frozen. Spec drift found during impl routes back to `feature.plan`.
- Outward-facing actions (push, PR, release) need an explicit owner yes.

## Known gaps in the design (resolved here; confirm at the plan gate)

| # | Gap | Resolution in this plan |
|---|---|---|
| G1 | `flow/tests/run.sh` caps doctrine at 700 bytes; D1 adds about 450 | Task 1.1 replaces the byte cap with an explicit new cap (1200) plus a line-delta test (<=11 lines) |
| G2 | The same suite bars state keys in doctrine (`(feature\|strategy\|setup\|quick)\.[a-z]+`); Decision 2 quotes `quick.fix` | Doctrine says "quick fix" in prose, no dotted key |
| G3 | The suite caps the average order at 250 bytes (243 today); 11 `accept:` clauses push it to about 285 | Task 2.1 raises the average cap to 300; the 400 per-block cap is unchanged |
| G4 | `feature.verify` is 392 bytes; no room for `accept:` | Task 2.1 trims its prose in the same edit |
| G5 | S1 is partly answered: `crates/vibe-spec/tests/fixtures/hooks/subagent-write-parent-skill.json` and `agent-spec-health.json` carry `agent_id` and `agent_type`; `main-write.json` carries neither | Task 3.1 verifies only what is still open (Agent-tool dispatched delegates, `quick.fix` root) |
| G6 | `policy.json` has no actor condition, and `decide` returns one verdict per path (two rules on `src/*` collide) | Task 3.2 adds an optional `actor` on an arm of the existing `src-tests` rule |
| G7 | The guard exists three times: `flow/engine` (JS), `crates/vibe-flow` (Rust), `detect-context.sh` plus `flow/hooks-fallback` (bash) | Bash fallback stays actor-blind and degrades to no warn; pinned by test |
| G8 | "n of 3" in D5 has no storage | Task 4.1 keeps a per-state counter in the runtime log dir, reset when the cursor changes |
| G9 | `vibe-flow` is the Rust binary; `vibe` is the JS engine | Verbs ship in both, with parity entries (Task 2.5) |
| G10 | Non-Claude hosts have no hook integration (`install.sh` header) | D5 ships for Claude only; doctor reports the rest as skipped (Task 4.3) |

## Step 1 — D3 + D1 (prose only)

### Task 1.1: Failing tests, level-channel pin, cap changes

**Files:**
- Modify: `flow/tests/run.sh` (the "skills-v2" block near the lines that assert `doctrine stays within 700 bytes` and the protocol sentence)
- Create: `flow/engine/tests/conductor.test.mjs` (new; discovered by `flow/engine/tests/run.mjs`; helpers `test`, `assertEqual`, `makeSandbox`, `runCommand` from `./run.mjs`)

- [ ] **Step 1: Capture the level baseline before any prose change.** In a sandbox cursor `feature.impl`, feature `widget` (pattern: `flow/engine/tests/hook.test.mjs` sandboxes), run the engine's `render user-prompt.level` and copy the exact bytes into the new test as a string constant, together with the same capture for `idle` and `quick.fix`. Save the raw capture in `.superpowers/conductor-role/level-baseline.txt`.
- [ ] **Step 2: Write the tests (they must fail or pass for the right reason).**
  - `conductor.test.mjs`: `level channel is byte-identical for idle, feature.impl, quick.fix` (passes now; stays green through every step).
  - `flow/tests/run.sh`: protocol sentence test: the `## Delegation protocol` section does NOT contain `self-execute it if` and DOES contain `explicit word` (fails now).
  - `flow/tests/run.sh`: doctrine contains `You conduct this flow` and `quick fix` (fails now).
  - `flow/tests/run.sh`: replace `-le 700` with `-le 1200` (message `doctrine stays within 1200 bytes`); add `doctrine delta is at most 4 lines` asserting the doctrine block is <=11 lines (baseline 7).
  - Keep the existing no-state-key assertion unchanged; it enforces G2.
- [ ] **Step 3: Run and confirm only the three new content assertions fail.**

**Verify:** `bash flow/tests/run.sh 2>&1 | tail -30` shows exactly the protocol and doctrine-content assertions failing; `node flow/engine/tests/run.mjs conductor` passes the level pin.

### Task 1.2: Edit `flow/SKILL.md` (D3 + D1)

**Files:**
- Modify: `flow/SKILL.md` (`## Delegation protocol` paragraph; `<!-- vibe:doctrine -->` block)

- [ ] **Step 1: D3.** Replace the first sentence of `## Delegation protocol` with the design text: "Delegate each state procedure. If the delegate is unavailable, announce the degrade and run the step inline once; `doctor` reports which delegates are missing. Self-execution by choice needs the user's explicit word." Keep the `sonnet`/`opus` tier sentence and the "subagents receive no per-turn orders" sentence (existing assertions need `sonnet` and `opus` in that section). `quick.triage` order stays `self-scope`.
- [ ] **Step 2: D1.** Append one paragraph (one line, no dotted state keys) to the doctrine block: "You conduct this flow; delegates build. Each state: dispatch its delegate with the state's orders copied in, accept the result against the order's check, then run the transition. You write the cursor and verdicts only, except in a quick fix within its 3-file bound. Decide what spec, plan or code settle; ask the human only at the two gates, on scope escalation, before an irreversible step, or after 3 failed dispatches of one state."
- [ ] **Step 3:** Do not touch any `vibe:orders` block in this task.

**Verify:** `bash flow/tests/run.sh 2>&1 | tail -15` all green; `node flow/engine/tests/run.mjs doctrine conductor orders` green (doctrine/orders parity tests read the real `SKILL.md`); `bash flow/scripts/doctrine.sh | wc -c` is <=1200.

### Task 1.3: Regenerate mirrors and run the step gate

**Files:**
- Regenerate: `plugins/vibe/skills/vibe/SKILL.md`, `factory-plugin/skills/vibe/SKILL.md` (via `build-plugin.sh`)

- [ ] **Step 1:** `bash build-plugin.sh` (copies `flow/` into the two materialized trees).
- [ ] **Step 2:** If `flow/scripts/doctrine.sh` bytes did not change, no oracle row is needed; confirm with `bash oracles/check.sh`.
- [ ] **Step 3:** Run the full gate once, alone.

**Verify:**
- `bash build-plugin.sh --check` exits 0.
- `bash oracles/check.sh` exits 0.
- `bash tests/run.sh 2>&1 | tail -20` exits 0.
- `vibe-spec validate --strict` exits 0.
- `grep -rn "self-execute it if the delegate" flow plugins factory-plugin` prints nothing.

Commit: `docs(flow): name the root as conductor`

## Step 2 — D2 + D6 (engine blocks, `status`, `dispatch`)

### Task 2.1: `accept:` clause in every non-idle order

**Files:**
- Modify: `flow/SKILL.md` (every `vibe:orders:*` block except idle, which lives in `flow/state-machine.json`)
- Modify: `flow/tests/run.sh` (average cap 250 -> 300; new `accept:` test)

- [ ] **Step 1: Failing test first.** In `flow/tests/run.sh`, next to the existing 400-byte loop, assert that for every state from `jq -r '.states | keys[]'` except `idle`, `orders.sh <state>` contains `accept:`; collect missing states into a variable and `assert_eq` it to the empty string (same style as `over_budget`). Change the average assertion to `-le 300` with message `average orders block stays within 300 bytes`. Add a conduct-rubric guard: no order block contains `Never write` (the rubric lives in `flow.conduct`, Task 2.2).
- [ ] **Step 2: Author the clauses** (replace prose the order already carries; do not append blindly). Template per design: `· accept: <artifact exists + check> ·` placed before `done →`. Per state:
  - `setup.detect`: `accept: report lists missing and present items`
  - `setup.apply`: `accept: requested items present, no clobbered file`
  - `strategy.brainstorm`: `accept: direction stated in scratch`
  - `strategy.spec`: `accept: vibe-spec validate passes`
  - `feature.design`: `accept: docs/superpowers/specs/*-<feature>-design.md exists`
  - `feature.plan`: `accept: plan exists, Spec: links the design, each task has a check`
  - `feature.impl`: `accept: each plan task has a passing test`
  - `feature.verify`: `accept: receipt verdict is set` (trim existing prose to stay <=400; G4)
  - `feature.compound`: `accept: lesson appended, branch finished`
  - `quick.triage`: `accept: scope and check named`
  - `quick.fix`: `accept: tests pass in <=3 files`
  - `quick.verify`: `accept: receipt verdict is set`
  Wording may be tightened, but each clause must be checkable and must not contain `confirm`.
- [ ] **Step 3: Measure.** `for s in $(jq -r '.states|keys[]' flow/state-machine.json); do printf '%s %s\n' $s "$(bash flow/scripts/orders.sh $s | wc -c)"; done`; every value <=400 and the mean <=300.

**Verify:** `bash flow/tests/run.sh 2>&1 | tail -20` green; `node flow/engine/tests/run.mjs orders` green (`orders.test.mjs` reads the real `SKILL.md`); level pin (`node flow/engine/tests/run.mjs conductor`) still green.

### Task 2.2: `flow.conduct` block on the edge channel

**Files:**
- Create: `flow/content/blocks/flow/conduct.md` (id `flow.conduct`, channels `[user-prompt.edge]`; front matter and `<!-- vibe:summary -->` wrapper as in `flow/content/blocks/flow/edge.md`)
- Modify: `flow/content/vibe.default.json` (`user-prompt.edge.blocks` -> `["flow.edge", "flow.conduct"]`)
- Modify: `flow/engine/tests/content.test.mjs`, `flow/engine/tests/hook.test.mjs` (assertions), `flow/engine/tests/conductor.test.mjs`

- [ ] **Step 1: Failing tests.**
  - `conductor.test.mjs`: composing `user-prompt.edge` for `feature.impl` contains `conduct: dispatch → accept → advance`, is <=15 lines, and orders appear before the rubric.
  - `hook.test.mjs` (edge-trigger cases): the turn after a cursor move carries the rubric once; a second turn in the same state does not (edge cadence).
  - `conductor.test.mjs`: level pin still byte-identical; `user-prompt.level` blocks still `["flow.level"]`.
  - `content.test.mjs`: `render --check` clean on the shipped tree.
- [ ] **Step 2: Create the block.** Summary text from design D2: `conduct: dispatch → accept → advance. Accept = the order's artifact exists and its check passes. Gap → re-dispatch with the finding (max 3, then ask the human). Never write the state's artifact yourself.` Body prose explains cadence, like the sibling blocks. A project `vibe.json` that replaces `user-prompt.edge.blocks` opts out; the repo's own `vibe.json` does not, so no change there.
- [ ] **Step 3: Wire** the block id into `vibe.default.json`.

**Verify:** `node flow/engine/tests/run.mjs conductor content hook render` green; `node flow/engine/cli.mjs render --check` exits 0; `node flow/engine/cli.mjs render --list | grep -A3 'user-prompt.edge'` lists both blocks.

### Task 2.3: `status` verb (JS)

**Files:**
- Create: `flow/engine/commands/status.mjs`
- Modify: `flow/engine/cli.mjs` (`COMMANDS` array; the file is byte-fresh against `oracles/js/cli.mjs`)
- Modify: `tests/oracles/accepted-divergences.tsv` (new row for `js/cli.mjs`)
- Create: `flow/engine/tests/status.test.mjs`

Output contract (stable, line-oriented, `key: value`): `state`, `feature`, `next` (comma list, from the machine), `delegate` (first entry of the state's `delegates`, else `none`), `tier` (parsed from the order's `(<tier>` token, else `none`), `artifact` (`present|absent|n/a`, resolved from the state's `writes[0]` with `<feature>` interpolated and glob-expanded), `evidence` (verdict from the receipt frontmatter, else `none`). Read-only, always exit 0, no jq, degrade on a missing cursor to `state: idle`.

- [ ] **Step 1: Failing tests first** (`status.test.mjs`, patterns from `orders.test.mjs` and `doctor.test.mjs`: sandbox via `makeSandbox`, real `SKILL.md`/machine copied in). One golden-output test per state in `state-machine.json` (13), an absent-cursor test, a corrupt-cursor test, an artifact present vs absent test for `feature.design`, an evidence verdict test for `feature.verify`.
- [ ] **Step 2: Implement** with the existing primitives only: `resolveSkillsDir`/`resolveVibeDir` (`root.mjs`), `readCursor` (`cursor.mjs`), `loadMachine` (`machine.mjs`), `runOrders` (`commands/orders.mjs`). Do not re-derive roots or parse the cursor directly.
- [ ] **Step 3: Register** `status` in `COMMANDS` and the help list; compute the new sha256 of `flow/engine/cli.mjs` and add the row (`shasum -a 256`), reason "register status and dispatch verbs".

**Verify:** `node flow/engine/tests/run.mjs status` green (13 goldens + controls); `node flow/engine/cli.mjs status` prints the 7 keys in a repo sandbox; `bash oracles/check.sh` exits 0 and `bash tests/oracles/run.sh` exits 0.

### Task 2.4: `dispatch` verb (JS)

**Files:**
- Create: `flow/engine/commands/dispatch.mjs`
- Modify: `flow/engine/cli.mjs` (`COMMANDS`; the sha row from Task 2.3 is recomputed)
- Modify: `flow/SKILL.md` (`## Delegation protocol`: replace "Copy the state's orders into each subagent prompt" with "Run `vibe-flow dispatch` and pass its output as the subagent prompt"; keep `sonnet` and `opus`)
- Modify: `tests/oracles/accepted-divergences.tsv` (recompute the `js/cli.mjs` live hash)
- Create: `flow/engine/tests/dispatch.test.mjs`

Output: a subagent prompt with three labelled sections: `orders:` (the resolved block, verbatim), `model:` (tier from the block), `write surface:` (the state's `writes` from the machine, `<feature>` interpolated). For `idle` and states with no delegate it prints `no delegate for <state>` and exits 0.

- [ ] **Step 1: Failing tests** (`dispatch.test.mjs`): golden output per delegating state (11), `idle` message, `<feature>` interpolation, orders text byte-equal to `orders.sh <state>` output (single-source pin), no `confirm` token invented.
- [ ] **Step 2: Implement** by calling the same `runOrders` and machine loader as `status.mjs`; share a small helper inside `status.mjs` exports rather than duplicating tier parsing.
- [ ] **Step 3: Edit the protocol sentence**, rerun `flow/tests/run.sh` (protocol still pins sonnet and opus).

**Verify:** `node flow/engine/tests/run.mjs dispatch status orders` green; `bash flow/tests/run.sh 2>&1 | tail -10` green; `bash oracles/check.sh` exits 0.

### Task 2.5: Rust `vibe-flow status` and `dispatch` plus parity

**Files:**
- Create: `crates/vibe-flow/src/status.rs`, `crates/vibe-flow/src/dispatch.rs`
- Modify: `crates/vibe-flow/src/lib.rs`, `crates/vibe-flow/src/cli.rs` (new `Command::Status` and `Command::Dispatch` next to `Command::Orders`)
- Modify: `crates/vibe-flow/tests/cli.rs`
- Modify: `tests/parity/flow.json` (candidate cases comparing the Rust output with the JS engine for all 13 states; the JS engine is the reference because there is no frozen oracle for a new verb, so pin each as a new case, not an `expected-divergence`)

- [ ] **Step 1: Failing tests** in `crates/vibe-flow/tests/cli.rs`: `status` and `dispatch` goldens equal to the JS goldens (reuse the same expected strings; read them from a shared fixture under `crates/vibe-flow/tests/fixtures/` created here).
- [ ] **Step 2: Implement**, reusing `orders::run`, `machine`, `cursor` and `paths::Process`; no `unwrap`/`expect` outside tests.
- [ ] **Step 3:** Add parity corpus rows; run `tests/parity/run.sh`.
- [ ] **Step 4 (decision gate):** if the owner defers the Rust port, mark Task 2.5 deferred in the receipt and keep `vibe status|dispatch` (JS) as the shipped surface; do not remove the SKILL.md mention of `vibe-flow dispatch` without asking.

**Verify:** `cargo test --locked -p vibe-flow` green; `bash tests/parity/run.sh 2>&1 | tail -15` exits 0; `cargo clippy --locked -p vibe-flow -- -D warnings` exits 0.

### Task 2.6: Step gate

- [ ] Regenerate mirrors: `bash build-plugin.sh`.
- [ ] Regenerate the AGENTS.md managed rules block if `render agents-md --check` reports drift: `node .agents/skills/vibe/engine/cli.mjs render agents-md --write`.
- [ ] Re-run the level pin and the order-budget tests.

**Verify:** `bash build-plugin.sh --check` exit 0; `node flow/engine/cli.mjs render --check` exit 0; `node flow/engine/cli.mjs render agents-md --check` exit 0; `bash oracles/check.sh` exit 0; `bash tests/run.sh 2>&1 | tail -20` exit 0; `vibe-spec validate --strict` exit 0.

Commit: `feat(flow): add conduct rubric, status and dispatch`

## Step 3 — D4 (spike S1, then guard verdict)

### Task 3.1: Spike S1 — is there an agent identity in the PreToolUse payload? (INVESTIGATIVE)

**Files:**
- Read: `crates/vibe-spec/tests/fixtures/hooks/{main-write,subagent-write-parent-skill,subagent-write-own-skill,agent-spec-health}.json`, `crates/vibe-spec/src/hook.rs` (field `agent_id`), `tests/hooks/capture.sh`, `tests/hooks/capture-agent.sh`
- Create (scratch only): `.superpowers/conductor-role/s1-decision.md`
- Create if new captures are needed: `crates/vibe-flow/tests/fixtures/hooks/{root-write-impl,delegate-write-impl}.json`

No production code in this task. It produces a decision.

- [ ] **Step 1: Read the evidence already in the repo.** Existing fixtures show `agent_id` and `agent_type` on a subagent call and neither on the main-session call (G5). Record the field names and the fixtures' provenance.
- [ ] **Step 2: Close the open cases.** The open cases are (a) a delegate dispatched through the Agent tool by the root during a `feature.impl` flow (not a named agent definition), and (b) whether the same payload shape reaches `Edit|Write|MultiEdit|NotebookEdit|Bash` matchers in `.claude/settings.json`. If a live capture is needed, adapt `tests/hooks/capture-agent.sh` (needs the `claude` CLI, `jq`, network, and `CLAUDE_CODE_OAUTH_TOKEN`; ask the owner before running it; never print the token). If it cannot run, mark the case `unverified` and decide on the fixture evidence only.
- [ ] **Step 3: Write the decision file** with exactly one of:
  - `S1: GO` — root calls carry no `agent_id`; delegate calls carry `agent_id` (and `agent_type`) in the cases captured. List fixtures used.
  - `S1: NO-GO` — no discriminating field in a required case. List what was captured.
- [ ] **Step 4: Branch.**
  - **GO:** continue with Tasks 3.2 and 3.3.
  - **NO-GO:** skip Tasks 3.2 and 3.3 entirely. Record `D4 dropped: no agent identity` in the verification receipt and ask the human to amend the design (the design doc is frozen in impl; route via `feature.plan`). D1 to D3, D2/D6 and D5 stand alone.

**Verify:** `.superpowers/conductor-role/s1-decision.md` exists and its first line is `S1: GO` or `S1: NO-GO`; `git status --short` shows no change outside fixtures and scratch.

### Task 3.2: Actor-aware policy decision (only on S1: GO)

**Files:**
- Modify: `flow/engine/policy.mjs` (arm schema: optional `actor` of `"root"`; `decide(policy, relPath, state, actor)`), `flow/engine/commands/hook.mjs` (guard passes `root` when the payload has no `agent_id`, `delegate` otherwise), `flow/engine/commands/policy.mjs` (`policy decide` accepts `--actor`)
- Modify: `crates/vibe-flow/src/policy.rs`, `crates/vibe-flow/src/hook.rs`, `crates/vibe-flow/src/cmd/policy.rs`
- Modify: `tests/oracles/accepted-divergences.tsv` (`js/policy.mjs`, `js/commands/hook.mjs`, `js/commands/policy.mjs` live hashes)
- Tests: `flow/engine/tests/policy.test.mjs`, `flow/engine/tests/hook.test.mjs`, `crates/vibe-flow/tests/policy.rs`, `crates/vibe-flow/tests/gate.rs`, `flow/tests/run.sh` (bash fallback pin)

- [ ] **Step 1: Failing tests first.**
  - `policy.test.mjs`: an arm with `actor: "root"` matches only a root caller; with no actor given the arm is skipped (existing behaviour preserved for all current callers).
  - `hook.test.mjs`: PreToolUse payload without `agent_id` on `src/a.js` in `feature.impl` yields a warn (exit 0, text on stderr via the warnings relay); the same payload with `agent_id` yields no verdict.
  - `crates/vibe-flow/tests/policy.rs`: same two cases against a fixture `policy.json`.
  - `flow/tests/run.sh`: bash `detect-context.sh decide src/a.js` in `feature.impl` still prints allow (fallback is actor-blind; pinned divergence, G7).
- [ ] **Step 2: Implement** the arm filter in JS and Rust; keep first-matching-arm semantics. Unknown `actor` values make the rule malformed and are reported as a policy error, not ignored.
- [ ] **Step 3:** Recompute the accepted-divergence hashes.

**Verify:** `node flow/engine/tests/run.mjs policy hook` green; `cargo test --locked -p vibe-flow` green; `bash flow/tests/run.sh 2>&1 | tail -10` green; `bash oracles/check.sh` exit 0.

### Task 3.3: `root-write` arm in `content/policy.json` (only on S1: GO)

**Files:**
- Modify: `flow/content/policy.json` (rule `src-tests`: insert as the first arm `{ "states": ["feature.impl"], "actor": "root", "verdict": "warn", "reason": "the root conducts; dispatch the state's delegate (vibe-flow dispatch) instead of writing src or tests (current: {state})" }`; update the `$comment` rule count text if it states one)
- Regenerate: `AGENTS.md` managed rules block (the `agents-md` channel renders `{{invariants}}` from this file)
- Modify: `flow/engine/tests/policy.test.mjs`, `flow/engine/tests/render.test.mjs`, `flow/tests/run.sh`

- [ ] **Step 1: Failing tests.**
  - Shipped policy: `decide('src/x.rs', 'feature.impl', 'root')` is warn with the dispatch reason; `decide(..., 'delegate')` and `decide(..., undefined)` are allow.
  - **`quick.fix` exempt:** `decide('src/x.rs', 'quick.fix', 'root')` is allow (Decision 2).
  - Severity pin: no `block` verdict carries `actor` (Decision 1: warn for one release; promotion to block is a later release, out of scope here).
  - `renderInvariants` renders the new arm legibly, and `render agents-md --check` fails until regenerated.
- [ ] **Step 2: Edit** `policy.json`; regenerate the AGENTS.md block with `node .agents/skills/vibe/engine/cli.mjs render agents-md --write` (do not edit inside the markers by hand).
- [ ] **Step 3:** Check the guard text against the "restate in prose" lesson: the new reason appears only in the policy, never in doctrine or orders.

**Verify:** `node flow/engine/tests/run.mjs policy render` green; `cargo test --locked -p vibe-flow policy` green; `node flow/engine/cli.mjs render agents-md --check` exit 0; `bash flow/scripts/detect-context.sh decide src/x.rs` (bash path) unchanged and exit 0; `bash tests/run.sh 2>&1 | tail -20` exit 0.

Commit: `feat(flow): warn on root src writes in impl`

## Step 4 — D5 (`SubagentStop` event hook)

### Task 4.1: Engine side, host-neutral `subagent-stop` hook command

**Files:**
- Modify: `flow/engine/commands/hook.mjs` (new event `subagent-stop`; reuse `appendWarnLog`, `drainWarnLog`, `collapseWarnLines`, the inject path that composes `user-prompt.event`)
- Modify: `flow/engine/tests/hook.test.mjs`
- Create (if the payload shape is not in the repo): `flow/engine/tests/fixtures/subagent-stop.json`
- Modify: `tests/oracles/accepted-divergences.tsv` (`js/commands/hook.mjs`)

- [ ] **Step 1: Payload check (mini-spike).** `SubagentStop` payload fields are not captured in the repo (the only stop fixture is `stop.json`). Capture or document the fields used (`agent_id`, `agent_type`, `last_assistant_message`, `hook_event_name`); do not assume. Record in `.superpowers/conductor-role/subagent-stop-payload.md`.
- [ ] **Step 2: Failing tests** in `hook.test.mjs`: (a) with cursor `feature.design` and feature `widget`, a `subagent-stop` payload queues exactly one line `[vibe · delegate returned] feature.design · <headline>` plus the decision line from design D5, where the headline names the state and the artifact path from the machine write surface; (b) the next inject turn emits it once on the event channel and the following turn does not (drain); (c) idle cursor or malformed payload queues nothing and exits 0; (d) the dispatch counter: the 1st, 2nd, 3rd queued line says `n of 3`, the 3rd says to ask the human, and a cursor change resets n (G8; counter stored beside `warnings.log` in the runtime log dir, written atomically); (e) the level payload is unchanged (pin from Task 1.1).
- [ ] **Step 3: Implement.** Event text <=10 lines (event channel budget). Always exit 0.
- [ ] **Step 4:** Keep the headline data in the engine; the shim only forwards stdin.

**Verify:** `node flow/engine/tests/run.mjs hook conductor` green; `bash oracles/check.sh` exit 0.

### Task 4.2: Claude adapter wiring

**Files:**
- Create: `.claude/hooks/subagent-stop.sh` (thin shell over `.claude/hooks/_engine-hook.sh subagent-stop`; copy the shape of `.claude/hooks/stop-gate.sh`; `set -euo pipefail`)
- Modify: `.claude/settings.json` (add `SubagentStop` entry, command `bash "$CLAUDE_PROJECT_DIR/.claude/hooks/subagent-stop.sh"`, timeout 10)
- Modify: `flow/hooks/hooks.json` (plugin wiring, `${CLAUDE_PLUGIN_ROOT}/bin/hook.sh subagent-stop`) and `flow/bin/hook.sh` (its `case $event` whitelist currently admits only `pre-tool-use-guard|stop-gate`)
- Modify: `install.sh` and `flow/scripts/merge-settings.sh` (install the new hook and wire it; idempotent; never clobber user entries)
- Modify: `flow/tests/hooks.sh`, `flow/tests/adapters/run.sh` (`VIBE_HOOK_RE` at line 32 and the wiring checks near line 301)
- Modify: `tests/oracles/accepted-divergences.tsv` (`bash/flow/scripts/merge-settings.sh`, `bash/.claude/hooks/_engine-hook.sh` if touched)

- [ ] **Step 1: Failing tests.** `flow/tests/hooks.sh`: `hook.sh subagent-stop` is accepted (today it exits 0 for an unknown event, so assert it reaches the engine via the fake binary used by the discovery legs). `flow/tests/adapters/run.sh`: a fresh install wires `SubagentStop` into `.claude/settings.json`; re-running install is byte-identical (idempotence); uninstall removes only vibe entries.
- [ ] **Step 2: Implement** the shim, the settings entries, the installer wiring and the `hook.sh` whitelist. Hosts without an equivalent hook get nothing wired (Decision 3); engine stays host-neutral.
- [ ] **Step 3: Lint.** `shellcheck` every touched `*.sh` with the CI command.

**Verify:** `bash flow/tests/hooks.sh 2>&1 | tail -10` exit 0; `bash flow/tests/adapters/run.sh 2>&1 | tail -15` exit 0; `shellcheck .claude/hooks/subagent-stop.sh flow/bin/hook.sh install.sh flow/scripts/merge-settings.sh` prints nothing; `bash build-plugin.sh --check` exit 0 (regenerate with `bash build-plugin.sh` first, since `flow/hooks` and `flow/bin` are mirrored into the materialized trees).

### Task 4.3: Doctor reports `SubagentStop` per host

**Files:**
- Modify: `flow/engine/commands/doctor.mjs` (new check `adapter.subagent-stop`; do NOT add the shim to `HOOK_SCRIPTS`, which feeds the existing "all four" message), `crates/vibe-flow/src/doctor.rs`
- Tests: `flow/engine/tests/doctor.test.mjs`, `crates/vibe-flow/tests/` (doctor cases), `tests/parity/flow.json` (pin as expected divergence from `flow/scripts/doctor.sh`, which is frozen and unaware of the check)
- Modify: `tests/oracles/accepted-divergences.tsv` (`js/commands/doctor.mjs`)

- [ ] **Step 1: Failing tests.** Wired: line `ok adapter.subagent-stop` for Claude. Script present but not wired in `settings.json`: warn naming the gap. Absent: warn `re-run install.sh`. For OpenCode, Codex and Factory Droid (hosts per `install.sh` `HOST_IDS`): one informational line each, `skipped (no equivalent hook)`; never a failure. Doctor still exits 0 in every case (warn-only contract).
- [ ] **Step 2: Implement** in both engines; reuse `checkAdapter` helpers; keep output order deterministic.

**Verify:** `node flow/engine/tests/run.mjs doctor` green; `cargo test --locked -p vibe-flow` green; `bash tests/parity/run.sh 2>&1 | tail -10` exit 0; `node flow/engine/cli.mjs doctor | grep subagent-stop` prints the host lines.

### Task 4.4: Final gate and behavioural check

- [ ] **Step 1:** `bash build-plugin.sh` then `--check`; regenerate AGENTS.md block if `render agents-md --check` reports drift.
- [ ] **Step 2: Full gate, alone, in this order:** `bash oracles/check.sh`, `bash tests/oracles/run.sh`, `node flow/engine/tests/run.mjs`, `bash flow/tests/run.sh`, `bash flow/tests/hooks.sh`, `bash flow/tests/adapters/run.sh`, `cargo test --locked --workspace`, `bash tests/parity/run.sh`, `bash tests/run.sh`, `vibe-spec validate --strict`.
- [ ] **Step 3: Behavioural check (manual, recorded in the receipt).** Run one `feature.impl` session on a throwaway feature; count root `Edit`/`Write` calls on `src/**` and `tests/**` (transcript grep for tool calls without `agent_id`). Compare with a baseline session from before Step 3 of this plan. Target: 0 outside a announced degrade. If S1 was NO-GO, report the count only; there is no guard to measure.
- [ ] **Step 4: Receipt.** Write evidence to `.vibe/run/flow/evidence/feature-conductor-role.md` with frontmatter `verdict: passed|gaps_found|human_needed`, quoting command output per task.

**Verify:** every command in Step 2 exits 0; the receipt file exists with a `verdict:` frontmatter line.

Commit: `feat(flow): wire subagent-stop event line`

## Risks

1. **Budget collision (G1, G3, G4):** two existing byte caps conflict with the design as written. The plan edits the caps explicitly; a reviewer must accept the new numbers (doctrine 1200, average order 300) at the plan gate.
2. **Oracle freshness:** `flow/engine/cli.mjs` is byte-fresh against its oracle; every engine edit needs a correct accepted-divergence row, and a stale hash fails `oracles/check.sh`. Recompute hashes after the final edit of each file, not after each.
3. **Three guards (G7):** JS and Rust get the actor check; bash fallback does not. A node-less, binary-less target loses the D4 warn (graceful degrade, pinned).
4. **S1 scope:** `agent_id` is verified for named agents; Agent-tool delegates and the `quick.fix` root are the open cases. A false GO would warn on legitimate delegate writes; the arm is warn-only for one release by Decision 1.
5. **Rust scope (G9):** the design names `vibe-flow` verbs but is silent on the JS engine; Task 2.5 can be deferred by the owner without blocking Step 2's value.
6. **Host coverage (G10):** D5 only reaches Claude. Other hosts keep D1/D2/D6 value and get a doctor line.
7. **Materialized mirrors:** forgetting `bash build-plugin.sh` leaves stale `SKILL.md`, `hooks` and engine copies in `plugins/vibe` and `factory-plugin`; `--check` is in every step gate.
8. **Cache cost:** doctrine grows once (about 480 bytes) and replays on resume and compact; the level channel does not grow.
9. **`n of 3` counter (G8):** a new runtime file; stale counters must reset on cursor change and be gitignored (add to `.gitignore` beside `.vibe/last-inject` if it lands outside `.vibe/`).

## Traceability

| Design section | Tasks |
|---|---|
| D1 role statement in doctrine | 1.1, 1.2, 1.3 |
| D2 conduct rubric (edge) and `accept:` clauses | 2.1, 2.2, 2.6 |
| D3 close the escape hatch | 1.1, 1.2, 1.3 |
| D4 guard verdict, spike S1 | 3.1, 3.2, 3.3 |
| D5 `SubagentStop` event channel | 4.1, 4.2, 4.3 |
| D6 `status` and `dispatch` verbs | 2.3, 2.4, 2.5 |
| Decision 1 (D4 warn first, S1-gated) | 3.1, 3.3 (severity pin) |
| Decision 2 (`quick.fix` exempt, doctrine exception) | 1.2, 3.3 |
| Decision 3 (D5 across supporting hosts, doctor reports) | 4.2, 4.3 |
| Verification: every order `accept:` and <=400 bytes | 2.1 |
| Verification: level channel byte-identical | 1.1, 2.2, 4.1 |
| Verification: `flow.conduct` fits 15 lines; doctrine <=4 lines | 1.1, 2.2 |
| Verification: `status` and `dispatch` goldens per state | 2.3, 2.4, 2.5 |
| Verification: behavioural root-write count | 4.4 |
| Rollout order (1) D3+D1, (2) D2+D6, (3) S1 then D4, (4) D5 | Steps 1, 2, 3, 4 |
