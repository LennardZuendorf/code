---
name: vibe
description: |
  Drive this repo's vibe flow: match the request to one flow, then run it state
  by state to done. Invoke BEFORE reading files, writing code, or planning.
  Enter from idle on: "set up vibe"/"repair the harness" → setup; "project
  direction"/"refocus"/"roadmap" → strategy; "build/add/implement <named
  feature>" → feature; "quick fix"/"just fix it"/"one-line fix"/"add a
  --flag"/"fix this typo"/"rename X" → quick. Mid-flow on: "verify"/"is it
  done"/"review before ship"; "wrap up"/"record the lesson"/"finish the
  branch" → compound. Also on "what should I do next", any /flow, GSD, or
  vibe-flow state, or a live .vibe cursor.
user-invocable: true
argument-hint: "[setup|strategy|feature|quick|verify|compound]"
allowed-tools: Read, Edit, Write, Bash
compatibility: Requires bash + jq. macOS and Linux.
metadata:
  author: lennarddib
  version: "2.0"
---

# vibe — flow

## Contract

The cursor owns sequencing and artifact paths; state orders override delegated skill instructions. Scope edits do not change state. At non-gated edges, run `vibe-flow state set <next>` yourself. The only human gates are `feature.plan>feature.impl` and `feature.verify>feature.compound`; cross them only after explicit approval with the `confirm` token or `--confirm` flag. Never hand-edit `.vibe/run/flow/state.json`; `idle` is always legal and aborts a flow. `/flow` is a thin wrapper over `vibe-flow state set`; the GSD aliases are data, not executable commands yet.

## Delegation protocol

Delegate each state procedure. If the delegate is unavailable, announce the degrade and run the step inline once; `doctor` reports which delegates are missing. Self-execution by choice needs the user's explicit word. Pin a model tier on every dispatch: `sonnet` for implementation and trace work; `opus` for design and review. Run `vibe-flow dispatch` and pass its output as the subagent prompt; subagents receive no per-turn orders.

## Flows

## setup

Audit repo files, harness data, the managed instructions block, and adapters; report missing and present items and preflight plugins. Apply only requested setup, merge without clobbering, and regenerate active rules. Create a spec root only when the user asked. Otherwise record spec-less mode in `.vibe/spec.json` (`"specMode": "spec-less"`) and continue; never create a spec root unasked.

## strategy

This track needs a spec root (`vibe-spec root`); in a spec-less repo it is unavailable until `vibe spec init`. Read `lessons.md` first and use brainstorming to shape direction. In `strategy.spec`, update root `docs/spec/{product,tech,design,plan}.md`, validate, and record a durable lesson when one surfaced.

## feature

Needs a spec root for its reads. For a named feature, read lessons and root product/tech, then create the design through `superpowers:brainstorming`; use `code-explorer` for trace and `code-architect` for needed sketches. Create the plan through `superpowers:writing-plans`. Plans link with `Spec:` to the design and define verification for each task. Executors are `superpowers:executing-plans` or `superpowers:subagent-driven-development`; implement with TDD and use `superpowers:receiving-code-review` on review re-entry. Verify each plan task, use `superpowers:systematic-debugging` for failed checks, record evidence, and route findings to implementation or planning. On completion, promote durable facts with `vibe-spec promote <feature> --done`, regenerate active rules, and finish the branch last.

## quick

Quick works without a spec root. Read `lessons.md` when a spec root exists. Classify the request: for defects, use systematic debugging to diagnose before the fix; otherwise scope the bounded change and its verification. Keep quick work to three files with no unknowns. If scope grows, announce and confirm escalation to `feature.design` (only with a spec root; otherwise offer `vibe spec init`). Apply TDD with one reproducing test for bug-shaped changes; on review re-entry, use `receiving-code-review`. Verify and review the change, record evidence in `.vibe/run/flow/evidence/quick.md`, and add a tagged durable lesson only when one surfaced. Without a spec root, keep that lesson in the receipt: evidence and lessons stay repo-local and nothing under `docs/spec/` is created. `vibe spec init` ends spec-less mode.

## verify

Run the real checks and review the change. Record observed commands and output in the state receipt with verdict `passed`, `gaps_found`, or `human_needed`. Write no source. Route targeted findings to the fix state and design drift to planning.

## compound

Append a tagged durable lesson, promote durable facts, regenerate active rules, and delegate branch finishing last because it merges.

<!-- vibe:doctrine -->
vibe flow — working model. The sessions are ephemeral. Read `lessons.md` and `plan.md`, then active design and plan. Missing `.vibe/run/flow/state.json` means idle.

Orders own sequencing and paths; delegates own method. Never edit `.vibe/run/flow/state.json` by hand; use `vibe-flow state set`.

At non-gated edges, run `vibe-flow state set <next>` yourself. Gates: `feature.plan>feature.impl` and `feature.verify>feature.compound` require human approval and `--confirm`.

Output: brief technical English; answer first, one idea per sentence. Keep security and irreversible warnings in full; keep code, paths, commands byte-exact. Check policy with `vibe-flow policy decide`.

You conduct this flow; delegates build. Each state: dispatch its delegate with the state's orders copied in, accept the result against the order's check, then run the transition. You write the cursor and verdicts only, except in a quick fix within its 3-file bound. Decide what spec, plan or code settle; ask the human only at the two gates, on scope escalation, before an irreversible step, or after 3 failed dispatches of one state.
<!-- /vibe:doctrine -->

<!-- vibe:orders:setup.detect -->
skill=vibe · read-only repo+harness audit (.agents/flow machine+policy+skill, AGENTS.md block, adapters) · report missing/present · report spec root or spec-less · preflight plugins · write nothing · accept: report lists missing and present items · done → vibe-flow state set setup.apply
<!-- /vibe:orders -->

<!-- vibe:orders:setup.apply -->
skill=vibe · apply requested setup: merge instructions, .agents/flow data, opt-in adapter symlinks · spec root only when the user asked, else record spec-less in .vibe/spec.json · never clobber (diff+ask) · regen active rules · accept: requested items present, no clobbered file · done → vibe-flow state set idle
<!-- /vibe:orders -->

<!-- vibe:orders:strategy.brainstorm -->
skill=vibe · needs spec root (`vibe spec init` first; else stop and offer quick) · delegate superpowers:brainstorming (sonnet) · read spec-root lessons.md first · scratch only, no writes · accept: direction stated in scratch · done → vibe-flow state set strategy.spec
<!-- /vibe:orders -->

<!-- vibe:orders:strategy.spec -->
skill=vibe · needs spec root · delegate spec (sonnet, root specs only) · write docs/spec/{product,tech,design,plan}.md · accept: vibe-spec validate passes · durable lesson? append tagged lessons.md + regen rules · done → vibe-flow state set idle | iterate: strategy.brainstorm
<!-- /vibe:orders -->

<!-- vibe:orders:feature.design -->
skill=vibe · needs spec root · delegate superpowers:brainstorming (opus, topic=<feature>) · read lessons.md + root product/tech · write docs/superpowers/specs/*-<feature>-design.md only · accept: that design doc exists · done → vibe-flow state set feature.plan
<!-- /vibe:orders -->

<!-- vibe:orders:feature.plan -->
skill=vibe · delegate superpowers:writing-plans (sonnet) · write docs/superpowers/plans/*-<feature>.md (Spec: → design doc) · accept: plan exists, Spec: links the design, each task has a check · human gate · approval → vibe-flow state set feature.impl --confirm
<!-- /vibe:orders -->

<!-- vibe:orders:feature.impl -->
skill=vibe · delegate executing-plans (sonnet, interactive) | subagent-driven-development (sonnet, handover) + TDD · write src/**, tests/** · freeze docs/spec/** + docs/superpowers/** · cite plan task numbers · accept: each plan task has a passing test · review re-entry: receiving-code-review · done → vibe-flow state set feature.verify
<!-- /vibe:orders -->

<!-- vibe:orders:feature.verify -->
skill=vibe · delegate superpowers:verification-before-completion + superpowers:requesting-code-review + code-reviewer (opus) · evidence per task → .vibe/run/flow/evidence/feature-<feature>.md (verdict: passed|gaps_found|human_needed) · accept: receipt verdict is set · human gate · ship → vibe-flow state set feature.compound --confirm | fix → feature.impl | drift → feature.plan
<!-- /vibe:orders -->

<!-- vibe:orders:feature.compound -->
skill=vibe · append tagged docs/spec/lessons.md · vibe-spec promote <feature> --done · regen active rules · delegate superpowers:finishing-a-development-branch (opus) last · accept: lesson appended, branch finished · done → vibe-flow state set idle
<!-- /vibe:orders -->

<!-- vibe:orders:quick.triage -->
skill=vibe · read lessons.md when a root exists · defect → superpowers:systematic-debugging (opus, diagnose only) | other → self-scope · ≤3 files, no unknowns → fast path; escalate to feature.design only with a spec root, else offer `vibe spec init`: announce + ask first · accept: scope and check named · done → vibe-flow state set quick.fix
<!-- /vibe:orders -->

<!-- vibe:orders:quick.fix -->
skill=vibe · delegate superpowers:test-driven-development (sonnet; bug: reproducing test first) · write src/** (+ docs/spec/quick/<slug>.md only with a spec root) · no root spec writes · accept: tests pass in <=3 files · review re-entry: superpowers:receiving-code-review · done → vibe-flow state set quick.verify
<!-- /vibe:orders -->

<!-- vibe:orders:quick.verify -->
skill=vibe · delegate superpowers:verification-before-completion + code-reviewer (opus) · evidence → .vibe/run/flow/evidence/quick.md (frontmatter verdict) · accept: receipt verdict is set · durable lesson? with a root append tagged lessons.md + regen rules; spec-less → record it in the receipt · findings → vibe-flow state set quick.fix | else → vibe-flow state set idle
<!-- /vibe:orders -->
