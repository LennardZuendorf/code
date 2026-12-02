# conductor-role — design

Status: draft for review · Flow state: `feature.design`
Updated: 2026-12-01

## Problem

The root agent on vibe knows the flow's rules but not its own role. Nothing
tells it "you conduct; delegates build". Three gaps cause drift toward the
root agent writing code itself:

1. `vibe:doctrine` and `SKILL.md` say "orders own sequencing" and never name
   the root's role.
2. `SKILL.md` Delegation protocol allows "or self-execute it if the delegate
   is unavailable or the user chooses self". That clause is the escape hatch.
3. Orders are state labels (`delegate X (tier) · write Y · done → Z`). They
   give no accept check, no failure rule, no escalation rule.

## Reference: Vault's Henchman (Layer)

Five mechanisms, taken from `vault/code/apps/layer`:

| Mechanism | Henchman | vibe equivalent |
|---|---|---|
| Role is first line of context | "# You are the Henchman" | none today |
| Fixed sections: do / never / tools / style | `write_context` | doctrine has style + rules only |
| Tools are the role (delegate, read-all, escalate) | `task_work`, `work_overview`, `need_you` | `vibe-flow state set`, `doctor`, `orders` only |
| Pushed event with a decision rubric | `[villain-layer · tag]` + `WHAT_TO_DO` | `user-prompt.event` is empty |
| Default to deciding; closed escalation list; loop caps | `need_you` reasons; "go on" ×3 | gates are convention; no caps |

Not adopted: standing-orders store, lair UI, environment isolation. vibe is
one session driving phases, and the repo is the working directory.

## Constraints (from `docs/spec/lessons.md` and tests)

- Injected text is append-only. Class payload by trigger: level (every turn),
  edge (cursor change), event (something happened).
- Level channel: 2 lines max. Do not grow it.
- Each `vibe:orders:*` block: 400 bytes max (`flow/tests/run.sh`).
- Never restate in always-on prose what a hook enforces. State it in the
  guard's verdict at the moment of violation.
- Orders are authored once, in `SKILL.md`; only `<feature>` interpolates.
- No hook today distinguishes root from subagent calls. Unverified: whether
  the Claude Code hook payload carries an agent identity.

## Design

### D1. Role statement: doctrine (once), not the level line

Add to `vibe:doctrine` (SessionStart, replays on resume and compact), at most
4 lines:

```
You conduct this flow; delegates build. Each state: dispatch its delegate with the state's orders copied in, accept the result against the order's check, then run the transition. You write the cursor and verdicts only. Decide what spec, plan or code settle; ask the human only at the two gates, on scope escalation, before an irreversible step, or after 3 failed dispatches of one state.
```

The level line stays byte-identical. Cost: one-time, about 450 bytes.

### D2. Shared conduct rubric in the edge channel; orders stay short

New block `flow.conduct` on `user-prompt.edge` (injected on cursor change
only, 15-line budget). It carries the rubric every state shares:

```
conduct: dispatch → accept → advance. Accept = the order's artifact exists and its check passes. Gap → re-dispatch with the finding (max 3, then ask the human). Never write the state's artifact yourself.
```

Per-state orders gain only an `accept:` clause, replacing prose they already
carry, so each stays under 400 bytes. Example, `feature.design`:

```
skill=vibe · delegate superpowers:brainstorming (opus, topic=<feature>) · read lessons.md + root product/tech · accept: docs/superpowers/specs/*-<feature>-design.md exists · done → vibe-flow state set feature.plan
```

Compound orders are already near the cap (see lesson on 435 vs 400 bytes);
the shared rubric lives in `flow.conduct` so no order grows by more than the
`accept:` clause.

### D3. Close the self-execute escape hatch

Replace the `SKILL.md` Delegation protocol sentence with:

> Delegate each state procedure. If the delegate is unavailable, announce the
> degrade and run the step inline once; `doctor` reports which delegates are
> missing. Self-execution by choice needs the user's explicit word.

`quick.triage` keeps "self-scope": triage is read and classify, not build.
`quick.fix` keeps self-fix within its 3-file bound (see Decisions).

### D4. Enforcement through the guard verdict, gated on a spike

Do not add always-on prose beyond D1. When the root agent writes `src/**` or
`tests/**` in a delegated state, the guard's verdict says "dispatch a
delegate". This needs root-vs-subagent discrimination, so:

- **Spike S1:** capture a PreToolUse payload from a subagent call and from a
  root call. If an agent identity field exists, add a `root-write` rule to
  `content/policy.json` (warn first, block after one release).
- If no field exists, D4 is dropped. D1 to D3 and D5 stand alone.

Bash redirection still bypasses the guard; the existing Bash sniffer stays
warn-only.

### D5. Event channel: a delegate returned

Wire a `PostToolUse` hook (matcher `Agent|Task`) in the Claude Code adapter.
It returns one line as `additionalContext` in the same turn (see Amendments):

```
[vibe · delegate returned] <state> · <headline>
accept met → run the transition · gap → re-dispatch with the finding · 3 gaps in one state → ask the human
```

The headline names the state and the artifact path. The rubric repeats D2 in
decision form, but only on the turn it applies, which is the Henchman's
`WHAT_TO_DO` pattern. Adapter-specific; the engine side is host-neutral data.

### D6. Two verbs, not five

- `vibe-flow status`: one call returning cursor, feature, next legal states,
  the state's delegate and model tier, artifact present or absent, last
  evidence verdict. Replaces three reads at the start of a turn.
- `vibe-flow dispatch`: prints the subagent prompt for the current state:
  the orders block, the model tier, the write surface. Removes the manual
  step "copy the state's orders into each subagent prompt".

Deferred: `need-human`. Gates already use the `confirm` token and the rubric
names the escalation cases. Add it only if escalations prove unreliable.

## Rollout order

1. D3 + D1 (prose only, no engine change).
2. D2 + D6 (engine blocks and two CLI verbs, with tests).
3. S1 spike, then D4 if viable.
4. D5 (adapter hook).

Each step ships on its own and can be measured before the next.

## Verification

- Orders: every block ≤400 bytes (existing test) and every non-idle state's
  order has an `accept:` clause (new test).
- Level channel output is byte-identical before and after.
- `flow.conduct` fits the 15-line edge budget; doctrine delta ≤4 lines.
- `status` and `dispatch` have golden-output tests per state.
- Behavioural check: run a `feature.impl` session and count root `Edit/Write`
  calls on `src/**` before and after (target: 0 outside degrade).

## Non-goals

- Environment isolation like the Henchman's worktree-free room.
- A standing-orders store, a dashboard, or any UI.
- Replacing `/flow` or the GSD aliases.

## Decisions (from review)

1. **D4 severity:** warn for one release, then block. Applies only if spike S1
   finds an agent identity in the hook payload.
2. **`quick.fix`:** the root may fix up to 3 files itself, with no unknowns
   (the existing quick-flow bound). It dispatches when scope grows.
   Consequence: the `root-write` rule in D4 applies to `feature.impl` only.
   `quick.fix` is exempt, and D1's doctrine line needs the same exception:
   "…except in `quick.fix`, within its 3-file bound".
3. **D5 scope:** wire the delegate-return hook in the Claude adapter only.
   Other hosts skip D5; the engine side stays host-neutral data. `doctor`
   reports which hosts have it.

## Open questions

None blocking. Spike S1 outcome decides whether D4 ships.

## Amendments (post-implementation)

Recorded from the feature.verify receipt (`.vibe/run/flow/evidence/feature-conductor-role.md`,
"Design drift") and the main-reconciliation Task 2 report
(`.superpowers/sdd/2026-12-01-conductor-main-reconciliation/task-2-report.md`).
Where this section conflicts with the original design above, this section wins.

1. **D5 installed carrier.** The installed Claude plugin's `PostToolUse` matcher
   is `Edit|Write|MultiEdit|Agent|Task`. Its existing
   `vibe hook post-tool --host claude` route runs the embedded Rust runtime:
   per-file spec validation still runs for edits, and completed foreground
   delegate returns add acceptance context through the existing renderer.
   The installed path needs no Node and does not use a retired plugin mirror
   or source `flow/hooks/hooks.json`. The checkout's legacy
   `.claude/hooks/delegate-returned.sh` and `flow/bin/hook.sh delegate-returned`
   remain Node-based source compatibility only. They are not installed wiring.
   Context is intended for the same turn, not a `SubagentStop` queue drained
   at the next prompt. Actual live host delivery remains unverified.
2. **D5 text.** No `n of 3` counter. The hook text states
    "3 gaps in one state → ask the human". The root tracks its gaps.
3. **Doctor check.** The id is `adapter.delegate-returned`, not
   `adapter.subagent-stop`. Embedded flow doctor describes the bundled
   PostToolUse route and does not demand legacy shell files or Node.
   Use `vibe doctor --claude` to check install activation. Source-layout
   compatibility checks remain separate. Non-Claude hosts skip D5.
4. **D4 ships warn-only.** The `root-write` arm applies to `feature.impl`
   only; `quick.fix` is exempt. In the unified hook path, only documented Claude
   `agent_id` semantics identify the actor: absent/null means root; a present
   value, including an empty string, means delegate. Other hosts supply no
   verified actor and gain no root-only warning; actor-blind blocks still run.
   Promotion to `block` needs live captures of:
    (a) delegate `Bash`, `MultiEdit` and `NotebookEdit` payloads carrying
    `agent_id`; (b) the root under `claude --agent`. Shell-level writes
    (`>`, `tee`, `cp`, `sed -i`, `git apply`, `node -e`) bypass the guard by
    design.
5. **Caps.** Doctrine cap is 1120 bytes (was 700), with a check of at most 11
   lines. Average order cap is 275 bytes (was 250), as checked in
   `flow/tests/run.sh`. Per-block cap stays 400.
6. **Bash fallback is actor-blind.** The Rust, JS and bash guards are
    consistent for `--actor`. `detect-context.sh decide` without an actor
   allows writes in `feature.impl`; the root-write hook warning requires a
   verified Claude actor, not an inferred identity on another host.
7. **D5 eligibility.** The unified Claude return path requires normalized tool
   `Agent` or `Task`, absent/null `agent_id`, exactly
   `tool_response.status == "completed"`, `tool_input.run_in_background` not
   true, and a valid non-idle cursor whose machine entry can be loaded.
   Malformed payloads, absent/unknown status, `async_launched`, nested calls,
   background launches, absent/invalid/idle cursors and other hosts emit no
   return context. Only state, sanitized artifact surface and the decision
   rule are returned; prompt and response content are not echoed. Source-only
   JS compatibility accepts some older response shapes without explicit
   completion status; it is not proof of installed support.
8. **D6 embedded metadata.** Status and dispatch use the path-aware machine
   loader through `FlowPaths`, so a cursor-only checkout can use embedded
   metadata. The authoritative `.vibe/run/flow/state.json` cursor wins over a
   stale legacy cursor. Unified `vibe flow status` and `vibe flow dispatch`
   retain the standalone command contracts.
9. **D2 embedded conduct.** Rust reads the canonical `vibe:summary` from
   `content/blocks/flow/conduct.md` through `FlowPaths`. It emits the summary
   once per moved dispatch edge, after the orders, excluding `quick.fix`.
   Quiet prompts and non-dispatch edges omit it; level bytes stay unchanged.
   A project `vibe.json` replacement of `user-prompt.edge.blocks` opts out
   only in JS. Rust does not implement that channel override.

The CLI and payload tests cover these routes and eligibility rules. No live
Claude session verified actual context delivery or every actor payload variant.
Keep that delivery/identity gap explicit; `accept:` clauses still carry the
decision rule if the host does not deliver the event context.
