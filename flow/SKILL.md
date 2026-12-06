---
name: flow
description: >-
  Use this ALWAYS once work is inside the vibe flow: it owns the cursor, the 13 states, the three
  human gates and the per-turn orders. Trigger on any /flow command, any vibe-flow state, "what
  should I do next", "where are we", "advance/abort the flow", or when the `vibe` root skill
  routes here. NOT the entry point - the `vibe` skill decides what kind of work this is - and NOT
  the spec itself: load `spec` for the rules a state writes.
user-invocable: true
argument-hint: "[setup|strategy|feature|quick]"
allowed-tools: Read, Edit, Write, Bash
compatibility: Requires bash + jq. macOS and Linux.
metadata:
  author: lennarddib
  version: "3.0"
---

# flow — the vibe state machine

Loaded by the root `vibe` skill. It owns sequencing; the cursor and the state orders below win
over any delegated skill's idea of what comes next.

## What vibe is

`vibe` is one binary that installs into every supported agent host and runs this repository's
workflow. It keeps two records apart: `docs/spec/` is durable memory — what the product is, why,
and the rules — and `.vibe/run/flow/state.json` is the disposable cursor: which state runs next.

Six skills ship together. `vibe` is the root: it routes and owns precedence. `spec` writes the
spec root only. This skill, `flow`, owns the cursor once a flow starts. `review` holds the
severity rubric and the verdict contract. `task` gives multi-repo work its own workspace.
`config` owns the store every host is projected from. Hosts:
Claude Code, Codex, Factory Droid, OpenCode, Hermes, OMP.

Cold start: a missing `.vibe/run/flow/state.json` means `idle`. Run `vibe flow status` to read the
cursor and `vibe flow orders` for the current state's orders. `vibe install` wires the hosts.

## Contract

The cursor owns sequencing and artifact paths; state orders override delegated skill instructions. Scope edits do not change state. At non-gated edges, run `vibe-flow state set <next>` yourself. The only human gates are `feature.plan>feature.impl`, `feature.verify>feature.compound` and `strategy.brainstorm>strategy.spec`; cross them only after explicit approval with the `confirm` token or `--confirm` flag. Never hand-edit `.vibe/run/flow/state.json`; `idle` is always legal and aborts a flow. `/flow` is a thin wrapper over `vibe-flow state set`; the GSD aliases are data, not executable commands yet.

## Delegation protocol

Delegate each state procedure. If the delegate is unavailable, announce the degrade and run the step inline once; `doctor` reports which delegates are missing. Self-execution by choice needs the user's explicit word. Pin a model tier on every dispatch: `sonnet` for implementation and trace work; `opus` for design and review. Run `vibe-flow dispatch` and pass its output as the subagent prompt; subagents receive no per-turn orders.

## States

Thirteen states with compound `<flow>.<phase>` names. `idle` is always legal and aborts a flow.

| state | next | gate |
|---|---|---|
| `idle` | setup.detect, strategy.brainstorm, feature.design, quick.triage | — |
| `setup.detect` | setup.apply, idle | — |
| `setup.apply` | idle | — |
| `strategy.brainstorm` | strategy.spec, idle | **human approves direction** |
| `strategy.spec` | strategy.brainstorm, idle | — |
| `feature.design` | feature.plan, idle | — |
| `feature.plan` | feature.impl, feature.design, idle | **human approves plan + impl mode** |
| `feature.impl` | feature.verify, idle | — |
| `feature.verify` | feature.compound, feature.impl, feature.plan, idle | **human approves ship** |
| `feature.compound` | idle | — |
| `quick.triage` | quick.fix, feature.design, idle | — |
| `quick.fix` | quick.verify, idle | — |
| `quick.verify` | quick.fix, idle | — |

## setup

Audit repo files, harness data, the managed instructions block, and adapters; report missing and present items and preflight plugins. Apply only requested setup, merge without clobbering, and regenerate active rules. Create a spec root only when the user asked. Otherwise record spec-less mode in `.vibe/spec.json` (`"specMode": "spec-less"`) and continue; never create a spec root unasked.

A Claude Code on the web session starts in a fresh container, so the environment's setup script installs vibe at user scope (`vibe install --claude-cloud`) and writes nothing into the repo. Commit the `AGENTS.md` vibe block from a local checkout first (`vibe install --claude --local`); write no hooks or settings into the repo. Point at the README's "Claude Code on the web" recipe for the script. Other cloud agents are not supported yet.

## strategy

Strategy owns the spec's rules: principles, requirements, decisions and milestones (D56). This track needs a spec root (`vibe-spec root`); in a spec-less repo it is unavailable until `vibe spec init`. Read the hubs, the decisions index, open `questions/tension-*` notes and lessons, then shape direction through brainstorming. The human approves the direction at the gate. In `strategy.spec`, update the root hubs and rule notes, resolve or carry each tension note, validate, and record a durable lesson when one surfaced.

## feature

Needs a spec root for its reads; in a spec-less repo offer `vibe spec init` or route to `quick` first, and never create a root unasked. For a named feature, read lessons and the root hubs, then create the design through `superpowers:brainstorming`. The design's `## Context` names what it serves and the rules that constrain it, or `none`. A feature conforms to the spec and never edits its rules; a conflict becomes a `questions/tension-<slug>.md` note (`type: question`) for strategy; use `code-explorer` for trace and `code-architect` for needed sketches. Create the plan through `superpowers:writing-plans`. Plans link with `Spec:` to the design and define verification for each task. Executors are `superpowers:executing-plans` or `superpowers:subagent-driven-development`; implement with TDD and use `superpowers:receiving-code-review` on review re-entry. Verify each plan task, use `superpowers:systematic-debugging` for failed checks, record evidence, and route findings to implementation or planning. Verify review (`superpowers:requesting-code-review`) checks the change against the rules the Context cites. On completion, promote only the shape changes the design declared, resolve or carry tension notes to the PR, remove the artifacts with `vibe-spec promote <feature> --done`, regenerate active rules, and finish the branch last with `superpowers:finishing-a-development-branch`.

## quick

Quick works without a spec root. Read `lessons.md` when a spec root exists. Classify the request: for defects, use systematic debugging to diagnose before the fix; otherwise scope the bounded change and its verification. Keep quick work to three files with no unknowns. If scope grows, announce and confirm escalation to `feature.design` (only with a spec root; otherwise offer `vibe spec init`). Apply TDD with one reproducing test for bug-shaped changes; on review re-entry, use `receiving-code-review`. Verify and review the change, record evidence in `.vibe/run/flow/evidence/quick.md`, and add a tagged durable lesson only when one surfaced. Without a spec root, keep that lesson in the receipt: evidence and lessons stay repo-local and nothing under `docs/spec/` is created. `vibe spec init` ends spec-less mode.

## verify

Run the real checks, then review the change with `vibe-flow review --record`: it spawns headless reviewer and verifier agents and derives the verdict `passed`, `gaps_found`, or `human_needed` into the state receipt. For a long run, use `vibe-flow review start`, then `vibe-flow review fetch <run> --wait 60`. When no host can run headless, fall back to `superpowers:requesting-code-review` with `code-reviewer` and record the verdict yourself. Write no source. Route targeted findings to the fix state and design drift to planning.

## compound

Append a tagged durable lesson, promote durable facts, regenerate active rules, and delegate branch finishing last because it merges.

<!-- vibe:doctrine -->
vibe flow — working model. The sessions are ephemeral. Read `lessons.md` and `plan.md`, then active design and plan. Missing `.vibe/run/flow/state.json` means idle.

Orders own sequencing and paths; delegates own method. Never edit `.vibe/run/flow/state.json` by hand; use `vibe-flow state set`.

At non-gated edges, run `vibe-flow state set <next>` yourself. Gates: `feature.plan>feature.impl`, `feature.verify>feature.compound` and `strategy.brainstorm>strategy.spec` need approval and `--confirm`.

Output: brief technical English; answer first, one idea per sentence. Keep security and irreversible warnings in full; keep code, paths, commands byte-exact. Check policy with `vibe-flow policy decide`.

You conduct this flow; delegates build. Each state: dispatch its delegate with the state's orders, accept the result against the order's check, then transition. You write the cursor and verdicts only, except in a quick fix within its 3-file bound. Decide what spec, plan or code settle; ask the human only at gates, on scope escalation, before an irreversible step, or after 3 failed dispatches of one state.
<!-- /vibe:doctrine -->

## Orders (D12)

Per-turn orders, one byte-stable block per skill-owning state; only `<feature>` interpolates.
`vibe flow orders` resolves the current one.

<!-- vibe:orders:setup.detect -->
skill=vibe · read-only audit: .agents/flow machine+policy+skill, AGENTS.md block, adapters · report missing/present · preflight plugins · write nothing · accept: report lists both · done → vibe-flow state set setup.apply
<!-- /vibe:orders -->

<!-- vibe:orders:setup.apply -->
skill=vibe · apply requested setup: merge instructions, .agents/flow data, spec root if asked else spec-less, opt-in symlinks · never clobber (diff+ask) · regen active rules · accept: items present, no clobbered file · done → vibe-flow state set idle
<!-- /vibe:orders -->

<!-- vibe:orders:strategy.brainstorm -->
skill=vibe · no root → vibe spec init · delegate superpowers:brainstorming (sonnet) · read hubs, decisions, tensions, lessons · scratch only · accept: direction stated · human gate · approval → vibe-flow state set strategy.spec --confirm
<!-- /vibe:orders -->

<!-- vibe:orders:strategy.spec -->
skill=vibe · delegate spec (sonnet) · rules: hubs, decisions, milestones · resolve or carry each tension note · accept: vibe-spec validate passes · lesson? append tagged lessons.md + regen rules · done → vibe-flow state set idle | iterate: strategy.brainstorm
<!-- /vibe:orders -->

<!-- vibe:orders:feature.design -->
skill=vibe · delegate superpowers:brainstorming (opus, topic=<feature>) · read lessons + hubs · write docs/superpowers/specs/*-<feature>-design.md + ## Context (Serves, Constrained-by) · rule conflict → conform or questions/tension-<slug>.md · accept: design exists · done → vibe-flow state set feature.plan
<!-- /vibe:orders -->

<!-- vibe:orders:feature.plan -->
skill=vibe · delegate superpowers:writing-plans (sonnet) · write docs/superpowers/plans/*-<feature>.md (Spec: → design) · accept: Spec: links the design, each task has a check · human gate: show Context + tension notes · approval → vibe-flow state set feature.impl --confirm
<!-- /vibe:orders -->

<!-- vibe:orders:feature.impl -->
skill=vibe · delegate executing-plans | subagent-driven-development (sonnet) + TDD · write src/**, tests/** · freeze docs/spec/** + docs/superpowers/** · cite plan tasks · accept: each plan task has a passing test · re-entry: receiving-code-review · done → vibe-flow state set feature.verify
<!-- /vibe:orders -->

<!-- vibe:orders:feature.verify -->
skill=vibe · delegate verification-before-completion · vibe-flow review --record (else code-reviewer (opus)), checks Context rules · evidence → .vibe/run/flow/evidence/feature-<feature>.md (verdict) · accept: verdict set · human gate · ship → vibe-flow state set feature.compound --confirm | fix → feature.impl | drift → feature.plan
<!-- /vibe:orders -->

<!-- vibe:orders:feature.compound -->
skill=vibe · append tagged lesson · promote declared shape changes only · tensions resolved or carried to PR · vibe-spec promote <feature> --done · regen rules · finishing-a-development-branch (opus) last · accept: lesson, branch done · done → vibe-flow state set idle
<!-- /vibe:orders -->

<!-- vibe:orders:quick.triage -->
skill=vibe · read lessons.md if a root exists · defect → superpowers:systematic-debugging (opus, diagnose) | other → self-scope · ≤3 files, no unknowns; else feature.design (needs root): ask first · accept: scope and check named · done → vibe-flow state set quick.fix
<!-- /vibe:orders -->

<!-- vibe:orders:quick.fix -->
skill=vibe · superpowers:test-driven-development (sonnet; bug: test first) · write src/** (+ docs/spec/quick/<slug>.md if a root) · no root spec writes · accept: tests pass in <=3 files · re-entry: superpowers:receiving-code-review · done → vibe-flow state set quick.verify
<!-- /vibe:orders -->

<!-- vibe:orders:quick.verify -->
skill=vibe · superpowers:verification-before-completion · vibe-flow review --record (else code-reviewer (opus)) · evidence → .vibe/run/flow/evidence/quick.md (verdict) · accept: verdict set · durable lesson? append tagged lessons.md if root, else in receipt · findings → vibe-flow state set quick.fix | else → vibe-flow state set idle
<!-- /vibe:orders -->