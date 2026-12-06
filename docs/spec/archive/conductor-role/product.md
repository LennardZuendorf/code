---
type: feature-product
feature: conductor-role
sibling: tech.md
parent: ../../product.md
updated: 2026-12-02
---

# Feature: Conductor Role — Product

The root agent in a vibe flow has an explicit job: it conducts, delegates
build. It dispatches each state's procedure, accepts the returned artifact
against the order's check, runs the transition, and writes only the cursor and
verdicts. The role is stated once in the SessionStart doctrine, repeated as a
shared rubric on the edge channel, and enforced at the moment of violation by
the guard verdict rather than by more always-on prose. Delegates report back
into the same turn, and two read-only verbs (`status`, `dispatch`) give the root
its position and the next prompt without hand-assembling either.

**Parent:** [../../product.md](../../product.md)
**Architecture:** [tech.md](tech.md)
**Plan:** [plan.md](plan.md)

---

## Scope

| | |
|---|---|
| **Owns** | `flow/content/blocks/flow/conduct.md`, `flow/content/policy.json`, `flow/bin/hook.sh`, `flow/scripts/merge-settings.sh`, `.claude/hooks/delegate-returned.sh`, `.claude/settings.json`, `flow/engine/commands/hook.mjs`, `flow/engine/commands/policy.mjs`, `flow/engine/commands/status.mjs`, `flow/engine/commands/dispatch.mjs`, `flow/engine/policy.mjs`, `flow/engine/cli.mjs`, `crates/vibe-flow/src/policy.rs`, `crates/vibe-flow/src/hook.rs`, `crates/vibe-flow/src/status.rs`, `crates/vibe-flow/src/dispatch.rs`, `crates/vibe-flow/src/doctor.rs`, `crates/vibe-flow/tests/fixtures/conductor/`, `tests/oracles/accepted-divergences.tsv`, `tests/parity/flow.json` |
| **Does not own** | The installer rewrite (#141) or its payload templates; the frozen oracles under `oracles/`; the flow cursor format; the two human gates; non-Claude host adapters |

`skill-revision` owns `flow/SKILL.md` and `flow/content/vibe.default.json`.
This feature's doctrine, delegation protocol and `accept:` clauses are edits
inside the first, and its rubric id is wired into the second; ownership of both
files stays with `skill-revision`. Likewise, the conductor assertions inside
`flow/tests/run.sh` are edits in a file the skill revision owns.


---

## Requirements

Each requirement names behaviour an agent, a test or a host can observe. R-IDs
are assigned once and never renumbered.

### Requirement: The root is named conductor once, in the doctrine (R1)

The SessionStart doctrine MUST state that the root conducts and delegates
build, and MUST carry the self-execution rule: run a step inline only after
announcing the degrade, or with the user's explicit word, except a quick fix
within its existing 3-file bound. The doctrine block MUST stay within 1120
bytes and 11 lines. The per-turn level channel MUST remain byte-identical.

#### Scenario: resume replays the role, not the level line

- **Given** a cursor in `feature.impl` for feature `widget`
- **When** a session starts or resumes
- **Then** the doctrine payload contains `You conduct this flow` and the level payload matches its pre-feature bytes

#### Scenario: the escape hatch is closed

- **Given** the shipped `flow/SKILL.md`
- **When** the delegation protocol is read
- **Then** it does not contain `self-execute it if the delegate` and it does contain `explicit word`

### Requirement: Every non-idle order carries a checkable accept clause (R2)

Each non-idle `vibe:orders:*` block MUST contain exactly one `accept:` clause
naming an artifact and a check the root can verify. No block MAY contain
`confirm` outside the gate orders or restate the shared rubric. Every block
MUST stay within 400 bytes and the mean across orders within 275 bytes.

#### Scenario: a state without an accept clause fails the suite

- **Given** the shipped `flow/SKILL.md`
- **When** every non-idle state's resolved order is inspected
- **Then** no state is missing `accept:`

#### Scenario: the budget holds

- **Given** the resolved orders for every state in `flow/state-machine.json`
- **When** their byte lengths are measured
- **Then** each is at most 400 bytes and the mean is at most 275

### Requirement: One conduct rubric rides the edge channel (R3)

A `flow.conduct` block MUST be composed into `user-prompt.edge` after the
orders: dispatch → accept → advance, with the gap rule (re-dispatch with the
finding, max 3, then ask the human) and the no-self-write rule with the quick
fix exception. The composed edge payload MUST stay within 15 lines and appear
only on a cursor change (edge cadence), never on the level channel.

#### Scenario: a cursor move carries the rubric once

- **Given** the edge channel composed for `feature.impl`
- **When** the cursor changes into that state
- **Then** the payload contains `conduct: dispatch → accept → advance` and the next quiet turn does not repeat it

### Requirement: The guard warns a root write of src or tests in impl (R4)

The shipped policy MUST carry a `src-tests` arm with `states: [feature.impl]`
and `actor: root` that returns `warn` with the dispatch reason. A delegate or a
caller naming no actor MUST be allowed, and `quick.fix` MUST be exempt. The
verdict MUST stay warn-only; promoting it to `block` is a later release. The
bash fallback remains actor-blind and MUST keep allowing the same write.

#### Scenario: root and delegate differ on the same path

- **Given** state `feature.impl`
- **When** `policy decide src/x.rs --actor root` runs
- **Then** it warns with the dispatch reason, while `--actor delegate` allows

#### Scenario: a stale fallback does not block

- **Given** the bash fallback with no actor
- **When** it decides `src/x.rs` in `feature.impl`
- **Then** it prints `allow`

### Requirement: A returned delegate reports into the same turn (R5)

A `delegate-returned` engine event MUST render, from the cursor and machine, a
headline naming the state and the state's artifact path, plus the decision
line: accept met → run the transition; gap → re-dispatch with the finding; 3
gaps in one state → ask the human. It MUST NOT print an `n of 3` counter, MUST
deliver once, and MUST keep two identical returns distinct. An idle or
malformed payload MUST be a silent exit 0. The Claude adapter wires it on
`PostToolUse` with matcher `Agent|Task` and returns `additionalContext`; other
hosts are `skipped`. `doctor` reports `adapter.delegate-returned`.

#### Scenario: the root sees the return before deciding

- **Given** a delegate returns while the cursor is `feature.design`
- **When** the PostToolUse hook runs
- **Then** the same turn receives `[vibe · delegate returned]` with the artifact path and the decision line

#### Scenario: nothing to report is silent

- **Given** an idle cursor or a payload with no usable fields
- **When** `delegate-returned` runs
- **Then** it exits 0 and delivers nothing

### Requirement: `status` and `dispatch` answer position and prompt (R6)

`status` MUST print exactly `state`, `feature`, `next`, `delegate`, `tier`,
`artifact`, `evidence` as `key: value` lines, always exit 0, report a missing
cursor as `idle` and a present invalid cursor as `invalid` plus the reason.
`dispatch` MUST print the resolved orders verbatim, the model tier and the
state's write surface, and MUST print `no delegate for <state>` for idle or a
state with no delegate. Both verbs MUST exist in the JS engine and the Rust
binary and MUST be pinned to the same golden files.

#### Scenario: one call replaces three reads

- **Given** a cursor in `feature.plan` for feature `widget`
- **When** `status` runs
- **Then** it names the legal next states, the delegate, the tier and whether the plan artifact exists

#### Scenario: the prompt is copied, not retyped

- **Given** any delegating state
- **When** `dispatch` runs
- **Then** its `orders:` section is byte-equal to that state's resolved order

---

## Non-goals

- Environment isolation, a standing-orders store, a dashboard or any UI.
- Replacing `/flow` or the GSD aliases.
- Blocking shell-level writes (`>`, `tee`, `cp`, `sed -i`, `git apply`); the
  Bash sniffer stays a warn-only text match.
- A Rust port of the delegate-returned hook; `hook.sh` routes that one event to
  the node tier by design.
