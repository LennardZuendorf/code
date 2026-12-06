---
type: feature-tech
feature: conductor-role
sibling: product.md
parent: ../../tech.md
updated: 2026-12-02
---

# Feature: Conductor Role — Architecture

The role is data plus thin verbs. `flow/SKILL.md` owns the doctrine, the
delegation protocol and the per-state `vibe:orders:*` blocks; `flow/content/`
owns the shared rubric and the actor-aware write policy; the flow engine and
`crates/vibe-flow` expose the same read-only `status` and `dispatch` contracts
behind shared golden files. The Claude adapter adds one PostToolUse script that
routes `delegate-returned` through the existing shim. Nothing is added to the
per-turn level channel.

**Parent:** [../../tech.md](../../tech.md)
**Requirements:** [product.md](product.md)
**Plan:** [plan.md](plan.md)

---

## Files

```
flow/SKILL.md                              # D1 doctrine, D3 protocol, accept: in every order
flow/content/blocks/flow/conduct.md        # flow.conduct summary, user-prompt.edge, when: dispatch
flow/content/vibe.default.json             # edge blocks: [flow.edge, flow.conduct]
flow/content/policy.json                   # src-tests rule: actor root arm in feature.impl
flow/bin/hook.sh                           # delegate-returned whitelisted, routed to node only
flow/scripts/merge-settings.sh             # five hook groups; keeps user entries, idempotent
.claude/hooks/delegate-returned.sh         # PostToolUse adapter script -> flow/bin/hook.sh
.claude/settings.json                      # PostToolUse matcher Agent|Task group
flow/engine/commands/hook.mjs               # delegate-returned event render
flow/engine/commands/policy.mjs             # policy decide --actor root|delegate
flow/engine/commands/{status,dispatch}.mjs  # the two read-only verbs
flow/engine/policy.mjs                     # Actor on an arm; unknown actor is malformed
crates/vibe-flow/src/{policy,hook}.rs       # actor-aware decide; agent_id -> root|delegate
crates/vibe-flow/src/{status,dispatch}.rs   # Rust twins, same goldens
crates/vibe-flow/src/{cli,cmd/policy}.rs     # status/dispatch commands; --actor
flow/engine/commands/doctor.mjs            # adapter.delegate-returned per host
crates/vibe-flow/src/doctor.rs             # same check in the binary
crates/vibe-flow/tests/fixtures/conductor/ # shared status/dispatch goldens
```

---

## Contract / API

### Actor on a policy arm

```json
{
  "states": ["feature.impl"],
  "actor": "root",
  "verdict": "warn",
  "reason": "the root conducts; dispatch the state's delegate (vibe-flow dispatch) instead of writing src or tests (current: {state})"
}
```

`actor` is optional and one of `root` or `delegate`. A rule whose arm names an
`actor` matches only a caller of that kind; a caller naming no actor skips it,
so every pre-existing caller keeps its verdict. Any other value makes the rule
malformed and is reported as a policy error, never silently ignored. The guard
derives the caller from the host payload: absent or null `agent_id` is `root`,
any value is `delegate`. The decision verb exposes the same switch as
`vibe policy decide <path> [state] --actor root|delegate` (the flag is read
anywhere among the operands).

### `status` output

Seven ordered `key: value` lines, always exit 0:

```
state: feature.impl
feature: widget
next: feature.verify,idle
delegate: superpowers:subagent-driven-development
tier: opus
artifact: absent
evidence: none
```

`next` comes from the machine's legal transitions; `tier` is the first
`(<tier>` token in the resolved order or `none`; `artifact` is
`present|absent|n/a` from the state's first write with `<feature>` interpolated;
`evidence` is the receipt verdict or `none`. A missing cursor prints
`state: idle`; a present invalid cursor prints `state: invalid` plus
`reason: <why>`.

### `dispatch` output

```
orders:
<the resolved order block, verbatim>
model: <tier>
write surface: <comma list from the machine, <feature> interpolated>
```

Idle or a state with no delegate prints `no delegate for <state>` and exits 0.

### `delegate-returned` event text

```
[vibe · delegate returned] <state> · <artifact path>
accept met → run the transition · gap → re-dispatch with the finding · 3 gaps in one state → ask the human
```

The event reads the cursor and machine; the artifact is the state's first write
surface with `<feature>` interpolated. It prints no counter, and the shim
forwards stdin unchanged. The Claude command is
`bash "$CLAUDE_PROJECT_DIR/.claude/hooks/delegate-returned.sh"` under
`PostToolUse` with matcher `Agent|Task`, timeout 10.

---

## Implementation Detail

### Shim routing

`flow/bin/hook.sh` admits `pre-tool-use-guard`, `stop-gate` and
`delegate-returned`. For `delegate-returned` it skips both the `vibe-flow`
binary tier and the bundled fallback and goes straight to
`$engine/cli.mjs hook delegate-returned`: the Rust hook knows only the two
write events and would exit silently. With neither node nor the engine the
shim prints its one-line note and exits 0.

### Channels and budgets

The level channel is untouched and pinned byte-identical. `flow.conduct` rides
`user-prompt.edge`, after the orders, on a cursor change only, with front
matter `when: dispatch` and `except: [quick.fix]` so non-delegating states and
the root-run quick fix never see it. The doctrine block is capped at 1120
bytes and 11 lines; each order block at 400 bytes; the order mean at 275 bytes;
the composed edge payload at 15 lines. `accept:` replaces prose the order
already carried rather than appending to it.

### Oracle and parity divergences

The frozen JS oracle normalises arms and drops the unknown `actor` key, so an
`actor` arm reads as an unconditional warn for `src/*` in `feature.impl` while
the live JS and Rust skip it for a delegate or an absent actor. Every such case
is pinned in `tests/parity/flow.json` with the reason "frozen oracle drops arm
key actor"; the corpus is regenerated from live `flow/`, never hand-edited.
The changed live files are also pinned in `tests/oracles/accepted-divergences.tsv`
(`js/policy.mjs`, `js/commands/{hook,policy,status,dispatch,doctor}.mjs`,
`js/cli.mjs`, `bash/flow/scripts/{merge-settings,doctor}.sh` and the policy
fixtures). `oracles/` is never edited.

### Graceful degradation

The bash fallback (`detect-context.sh decide`, `flow/hooks-fallback/`) is
actor-blind by design: it allows the same `feature.impl` write and the
divergence is pinned by a test. A target with no node and no fallback loses the
delegate-returned line and keeps the accept clauses, doctrine, rubric and
verbs. D5 reaches Claude only; other hosts get a doctor `skipped` line.

### Retired surfaces

The installer rewrite (#141) retired the shell installer's plugin
`hooks.json` and its adapter legs. This feature keeps the live Claude surface —
the repo's `.claude/settings.json`, the shim call and
`flow/scripts/merge-settings.sh` — and does not add a second installer path.
