---
type: feature-plan
feature: conductor-role
sibling: tech.md
parent: ../../plan.md
updated: 2026-12-02
---

# Feature: Conductor Role — Implementation Plan

Eleven units in four shippable steps: prose and pins first, then the edge
rubric and the two verbs in both engines, then the actor-aware guard, then the
returned-delegate event and its adapter wiring. Every unit starts with a test
or a pin that fails first; the installer-facing legs written before #141 are
retired with the shell installer and are not revived here.

**Parent:** [../../plan.md](../../plan.md)
**Requirements:** [product.md](product.md)
**Architecture:** [tech.md](tech.md)

**Feature gate:** none in the F1–F25 sequence. Branch work on PR #147.

---

## Unit Status

| Unit | Status | Note |
|---|---|---|
| conductor-role/1 | DONE | level pin, doctrine cap 1120/11 lines, failing prose assertions |
| conductor-role/2 | DONE | doctrine role statement and closed delegation protocol |
| conductor-role/3 | DONE | `accept:` clause in every non-idle order, average cap 275 |
| conductor-role/4 | DONE | `flow.conduct` on the edge channel |
| conductor-role/5 | DONE | `status` in JS and Rust, shared goldens |
| conductor-role/6 | DONE | `dispatch` in JS and Rust, shared goldens |
| conductor-role/7 | DONE | actor-aware policy and the `root` warn arm |
| conductor-role/8 | DONE | `delegate-returned` engine event |
| conductor-role/9 | DONE | Claude adapter wiring; plugin `hooks.json` leg retired by #141 |
| conductor-role/10 | DONE | `adapter.delegate-returned` doctor check per host |
| conductor-role/11 | DONE | final gate and verification receipt |

---

## Requirements Trace

| ID | Requirement | Units |
|---|---|---|
| R1 | [The root is named conductor once, in the doctrine](product.md#requirement-the-root-is-named-conductor-once-in-the-doctrine-r1) | conductor-role/1, conductor-role/2 |
| R2 | [Every non-idle order carries a checkable accept clause](product.md#requirement-every-non-idle-order-carries-a-checkable-accept-clause-r2) | conductor-role/3 |
| R3 | [One conduct rubric rides the edge channel](product.md#requirement-one-conduct-rubric-rides-the-edge-channel-r3) | conductor-role/4 |
| R4 | [The guard warns a root write of src or tests in impl](product.md#requirement-the-guard-warns-a-root-write-of-src-or-tests-in-impl-r4) | conductor-role/7 |
| R5 | [A returned delegate reports into the same turn](product.md#requirement-a-returned-delegate-reports-into-the-same-turn-r5) | conductor-role/8, conductor-role/9, conductor-role/10 |
| R6 | [`status` and `dispatch` answer position and prompt](product.md#requirement-status-and-dispatch-answer-position-and-prompt-r6) | conductor-role/5, conductor-role/6 |

---

## Key Technical Decisions

1. **Role stated once, rubric on the edge.** D1 adds one doctrine paragraph
   (SessionStart, replays on resume and compact); the shared conduct rule rides
   `user-prompt.edge` so the per-turn level channel stays byte-identical.
2. **`accept:` replaces prose, never appends.** Every non-idle order keeps its
   400-byte cap by trading redundant prose for a checkable clause; the mean
   cap moves from 250 to the measured 275.
3. **D4 is warn-only and gated on `agent_id`.** The guard derives `root` from an
   absent or null `agent_id` and `delegate` from any value; the policy arm is
   `feature.impl` + `root` only, `quick.fix` is exempt, and promotion to
   `block` is a later release.
4. **`delegate-returned` is node-only.** The Rust hook knows only the two write
   events, so the shim routes this event past the binary tier; a target with
   neither node nor the engine keeps the accept clauses and loses only the
   event line. The carrier is `PostToolUse` (`Agent|Task`) returning
   `additionalContext` in the same turn.
5. **Verbs are pinned by shared files, not parity.** The frozen oracle has no
   `status` or `dispatch`, so JS and Rust read the same golden outputs under
   `crates/vibe-flow/tests/fixtures/conductor/`.

---

## Step 1 — Doctrine and protocol (R1)

### conductor-role/1 — Pins and caps before prose

**Goal:** capture the level channel byte-for-byte and set the doctrine budget from the measured post-edit size.

**Requirements:** R1

**Files:**

```
flow/engine/tests/conductor.test.mjs   # level pin for idle, feature.impl, quick.fix
flow/tests/run.sh                      # doctrine <=1120 bytes, <=11 lines; protocol assertions
```

**Steps:**

- [x] Capture `render user-prompt.level` for idle, `feature.impl` and `quick.fix`; pin the exact bytes.
- [x] Replace the 700-byte cap with 1120 and add the 11-line delta check (679 + 436 = 1115 measured).
- [x] Assert the delegation protocol lacks `self-execute it if` and contains `explicit word`.

**Test scenarios:**

- The level pin passes before and after every later step.
- The cap and line-delta checks pass before the doctrine edit.

**Verification:** `node flow/engine/tests/run.mjs conductor` green; `bash flow/tests/run.sh` shows exactly the four new content assertions red before Task 1.2.

### conductor-role/2 — Doctrine role and closed protocol

**Goal:** state the conductor role once and close the self-execute escape hatch.

**Requirements:** R1

**Files:**

```
flow/SKILL.md   # vibe:doctrine paragraph; ## Delegation protocol first sentence
```

**Steps:**

- [x] Add the doctrine paragraph: conduct, dispatch, accept, transition; write only the cursor and verdicts; quick-fix 3-file exception.
- [x] Replace the protocol's self-execute sentence with the announced-degrade rule and the user's explicit word.
- [x] Keep the `sonnet`/`opus` tier sentence and the "subagents receive no per-turn orders" sentence.

**Test scenarios:**

- Doctrine contains `You conduct this flow` and `quick fix` with no dotted state key.
- Protocol contains `explicit word` and not `self-execute it if the delegate`.

**Verification:** `bash flow/tests/run.sh` green; `bash flow/scripts/doctrine.sh | wc -c` ≤1120.

---

## Step 2 — Rubric and verbs (R2, R3, R6)

### conductor-role/3 — Accept clause in every order

**Goal:** give every non-idle state an artifact-and-check acceptance rule without growing a block past 400 bytes.

**Requirements:** R2

**Files:**

```
flow/SKILL.md   # every vibe:orders:* block except idle
flow/tests/run.sh   # missing accept: gate; average <=275
```

**Steps:**

- [x] Add the missing-`accept:` loop over every non-idle state.
- [x] Trade redundant prose for the clause (feature.verify trims at least 14 bytes).
- [x] Measure every block and set the average cap to 275.

**Test scenarios:**

- No non-idle state is missing `accept:`.
- Every block ≤400 bytes; mean ≤275; no block contains `Never write` or a stray `confirm`.

**Verification:** `bash flow/tests/run.sh` green; orders parity test still reads the real `SKILL.md`.

### conductor-role/4 — Conduct rubric on the edge channel

**Goal:** ship the shared dispatch → accept → advance rubric once, on the edge turn.

**Requirements:** R3

**Files:**

```
flow/content/blocks/flow/conduct.md   # when: dispatch, except: [quick.fix]
flow/content/vibe.default.json        # user-prompt.edge.blocks += flow.conduct
flow/engine/tests/{conductor,content,hook}.test.mjs
```

**Steps:**

- [x] Create the one-line summary block with the gap and no-self-write rules.
- [x] Wire it after `flow.edge` in the edge channel.
- [x] Assert the edge payload stays ≤15 lines and the rubric appears once per cursor move.

**Test scenarios:**

- A cursor move into `feature.impl` carries the rubric after the orders; a quiet turn repeats nothing.
- `quick.fix` and non-delegating states never see it.

**Verification:** `node flow/engine/tests/run.mjs conductor content hook render` green; `render --check` exits 0.

### conductor-role/5 — `status` in both engines

**Goal:** one read-only call returns the root's position.

**Requirements:** R6

**Files:**

```
flow/engine/commands/status.mjs
flow/engine/cli.mjs
crates/vibe-flow/src/status.rs
crates/vibe-flow/tests/fixtures/conductor/status-<state>.txt
```

**Steps:**

- [x] Test the seven-key output per state, absent cursor and present-invalid cursor.
- [x] Implement from `readCursor`, `loadMachine` and `runOrders`; no re-derived roots.
- [x] Port the verb to Rust against the same golden files.

**Test scenarios:**

- Idle prints `state: idle`; invalid prints `state: invalid` plus `reason:`; each state matches its golden.
- `artifact` distinguishes present, absent and n/a.

**Verification:** `node flow/engine/tests/run.mjs status` and `cargo test -p vibe-flow status` green.

### conductor-role/6 — `dispatch` in both engines

**Goal:** print the subagent prompt instead of hand-copying orders.

**Requirements:** R6

**Files:**

```
flow/engine/commands/dispatch.mjs
flow/engine/cli.mjs
flow/SKILL.md   # protocol names the dispatch verb
crates/vibe-flow/src/dispatch.rs
crates/vibe-flow/tests/fixtures/conductor/dispatch-<state>.txt
```

**Steps:**

- [x] Test orders byte-equality with `orders.sh <state>`, the tier line and the write surface.
- [x] Implement on the same helpers as `status`; no invented `confirm` token.
- [x] Port to Rust and point the protocol at `vibe-flow dispatch`.

**Test scenarios:**

- Each delegating state matches its golden; idle and no-delegate states print `no delegate for <state>`.

**Verification:** `node flow/engine/tests/run.mjs dispatch status` and `cargo test -p vibe-flow dispatch` green.

---

## Step 3 — Actor-aware guard (R4)

### conductor-role/7 — Root write warns in impl

**Goal:** the guard verdict, not more prose, tells the root to dispatch.

**Requirements:** R4

**Files:**

```
flow/engine/policy.mjs, flow/engine/commands/{hook,policy}.mjs
crates/vibe-flow/src/{policy,hook}.rs, crates/vibe-flow/src/cmd/policy.rs
flow/content/policy.json      # src-tests: actor root arm, feature.impl only
flow/bin/hook.sh              # --actor plumbing
tests/parity/flow.json        # actor-arm expected divergences
tests/oracles/accepted-divergences.tsv
```

**Steps:**

- [x] Tests first: root warns on `src/a.js` in `feature.impl`; delegate and no-actor allow; `quick.fix` allows.
- [x] Parse `agent_id` (absent/null = root) and thread the actor through JS, Rust and `policy decide --actor`.
- [x] Keep the bash fallback actor-blind and pin its `allow` as a divergence.
- [x] Regenerate the parity corpus and pin every actor-arm case with its reason.

**Test scenarios:**

- Same path, different actor, different verdict; unknown actor makes the rule malformed.
- No `block` verdict carries `actor`.

**Verification:** `node flow/engine/tests/run.mjs policy hook`, `cargo test -p vibe-flow policy`, `bash oracles/check.sh` green.

---

## Step 4 — Returned delegate (R5)

### conductor-role/8 — `delegate-returned` engine event

**Goal:** render the returned delegate's position and the decision rule.

**Requirements:** R5

**Files:**

```
flow/engine/commands/hook.mjs
flow/engine/tests/hook.test.mjs
```

**Steps:**

- [x] Test the headline (state + artifact path) and the decision line with no `n of 3` counter.
- [x] Deliver once; keep identical returns distinct; idle or malformed payload exits 0 silently.
- [x] Keep the event text within the 10-line event budget.

**Test scenarios:**

- Two identical returns are both kept; the next turn does not repeat the line; the level payload is unchanged.

**Verification:** `node flow/engine/tests/run.mjs hook conductor` green.

### conductor-role/9 — Claude adapter wiring

**Goal:** route the event into the same turn on Claude.

**Requirements:** R5

**Files:**

```
flow/bin/hook.sh                    # whitelist + node-only route
.claude/hooks/delegate-returned.sh
.claude/settings.json               # PostToolUse Agent|Task, timeout 10
flow/scripts/merge-settings.sh      # five groups, idempotent, keeps user entries
flow/tests/hooks.sh
```

**Steps:**

- [x] Test that the shim reaches node past a fake `vibe-flow` binary and exits 0 with no node.
- [x] Add the event to the shim whitelist and the adapter script.
- [x] Wire the repo settings group and extend merge/unmerge to five groups.
- [x] Retire the plugin `hooks.json` assertion with #141; keep the repo settings assertion.

**Test scenarios:**

- Repo settings wire `delegate-returned.sh` on `PostToolUse` with matcher `Agent|Task`.
- Re-merge does not duplicate the group; unmerge preserves unrelated user settings.

**Verification:** `bash flow/tests/hooks.sh` and `flow/tests/run.sh`'s merge-settings block green; `shellcheck` silent.

### conductor-role/10 — Doctor reports the check per host

**Goal:** name a missing or unwired delegate-returned hook without failing.

**Requirements:** R5

**Files:**

```
flow/engine/commands/doctor.mjs
crates/vibe-flow/src/doctor.rs
flow/engine/tests/doctor.test.mjs
tests/parity/flow.json
```

**Steps:**

- [x] `ok adapter.delegate-returned` when wired; warn naming the gap when the script is present but unwired; warn to re-run `vibe install`.
- [x] Non-Claude hosts report one `skipped (no equivalent hook)` line each.
- [x] Pin the oracle divergence; the frozen doctor has no such check.

**Test scenarios:**

- Never a failure; output order deterministic.

**Verification:** `node flow/engine/tests/run.mjs doctor` and `cargo test -p vibe-flow doctor` green.

### conductor-role/11 — Final gate

**Goal:** prove the whole tree, not one suite.

**Requirements:** R1, R2, R3, R4, R5, R6

**Files:**

```
.vibe/run/flow/evidence/feature-conductor-role.md   # receipt (gitignored)
```

**Steps:**

- [x] Run the CI entry, the parity suites, `vibe-spec validate --strict` and `check-drift`.
- [x] Record the receipt verdict and the command output.

**Test scenarios:**

- The level channel is still byte-identical; every order still carries `accept:`; both verbs still match their goldens.

**Verification:** `bash tests/run.sh` prints `ALL SUITES PASSED`; `vibe-spec validate --strict` prints `Errors: 0`; `vibe-spec check-drift` has no superpowers WARN for this feature.
