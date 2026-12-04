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

The cursor owns sequencing and artifact paths; state orders override delegated skill instructions. Scope edits do not change state. At non-gated edges, run `vibe-flow state set <next>` yourself. The only human gates are `feature.plan>feature.impl`, `feature.verify>feature.compound` and `strategy.brainstorm>strategy.spec`; cross them only after explicit approval with the `confirm` token or `--confirm` flag. Never hand-edit `.vibe/run/flow/state.json`; `idle` is always legal and aborts a flow. `/flow` is a thin wrapper over `vibe-flow state set`; the GSD aliases are data, not executable commands yet.

## Delegation protocol

Delegate each state procedure. If the delegate is unavailable, announce the degrade and run the step inline once; `doctor` reports which delegates are missing. Self-execution by choice needs the user's explicit word. Pin a model tier on every dispatch: `sonnet` for implementation and trace work; `opus` for design and review. Run `vibe-flow dispatch` and pass its output as the subagent prompt; subagents receive no per-turn orders.

## Flows

## setup

Audit repo files, harness data, the managed instructions block, and adapters; report missing and present items and preflight plugins. Apply only requested setup, use spec for the baseline root, merge without clobbering, and regenerate active rules.

## strategy

Strategy owns the spec's rules: principles, requirements, decisions and milestones (D56). Without a spec root, offer `/spec setup` and go idle. Read the hubs, the decisions index, open `questions/tension-*` notes and lessons, then shape direction through brainstorming. The human approves the direction at the gate. In `strategy.spec`, update the root hubs and rule notes, resolve or carry each tension note, validate, and record a durable lesson when one surfaced.

## feature

For a named feature, read lessons and the root hubs when a spec root exists, then create the design through `superpowers:brainstorming`. The design's `## Context` names what it serves and the rules that constrain it, or `none`. A feature conforms to the spec and never edits its rules; a conflict becomes a `questions/tension-<slug>.md` note (`type: question`) for strategy; use `code-explorer` for trace and `code-architect` for needed sketches. Create the plan through `superpowers:writing-plans`. Plans link with `Spec:` to the design and define verification for each task. Executors are `superpowers:executing-plans` or `superpowers:subagent-driven-development`; implement with TDD and use `superpowers:receiving-code-review` on review re-entry. Verify each plan task, use `superpowers:systematic-debugging` for failed checks, record evidence, and route findings to implementation or planning. Verify review (`superpowers:requesting-code-review`) checks the change against the rules the Context cites. On completion, promote only the shape changes the design declared, resolve or carry tension notes to the PR, remove the artifacts with `vibe-spec promote <feature> --done`, regenerate active rules, and finish the branch last with `superpowers:finishing-a-development-branch`. Without a spec root, `git rm` the `docs/superpowers/` artifacts and append lessons to a `## Lessons` section after the managed block of `AGENTS.md`.

## quick

Read lessons and classify the request. For defects, use systematic debugging to diagnose before the fix; otherwise scope the bounded change and its verification. Keep quick work to three files with no unknowns. If scope grows, announce and confirm escalation to `feature.design`. Apply TDD with one reproducing test for bug-shaped changes; on review re-entry, use `receiving-code-review`. Verify and review the change, record evidence, and add a tagged durable lesson only when one surfaced; without a spec root it goes to a `## Lessons` section after the managed block of `AGENTS.md`.

## verify

Run the real checks and review the change. Record observed commands and output in the state receipt with verdict `passed`, `gaps_found`, or `human_needed`. Write no source. Route targeted findings to the fix state and design drift to planning.

## compound

Append a tagged durable lesson, promote durable facts, regenerate active rules, and delegate branch finishing last because it merges.

<!-- vibe:doctrine -->
vibe flow — working model. The sessions are ephemeral. Read `lessons.md` and `plan.md`, then active design and plan. Missing `.vibe/run/flow/state.json` means idle.

Orders own sequencing and paths; delegates own method. Never edit `.vibe/run/flow/state.json` by hand; use `vibe-flow state set`.

At non-gated edges, run `vibe-flow state set <next>` yourself. Gates: `feature.plan>feature.impl`, `feature.verify>feature.compound` and `strategy.brainstorm>strategy.spec` need approval and `--confirm`.

Output: brief technical English; answer first, one idea per sentence. Keep security and irreversible warnings in full; keep code, paths, commands byte-exact. Check policy with `vibe-flow policy decide`.

You conduct this flow; delegates build. Each state: dispatch its delegate with the state's orders, accept the result against the order's check, then transition. You write the cursor and verdicts only, except in a quick fix within its 3-file bound. Decide what spec, plan or code settle; ask the human only at gates, on scope escalation, before an irreversible step, or after 3 failed dispatches of one state.
<!-- /vibe:doctrine -->

<!-- vibe:orders:setup.detect -->
skill=vibe · read-only audit: .agents/flow machine+policy+skill, AGENTS.md block, adapters · report missing/present · preflight plugins · write nothing · accept: report lists missing and present · done → vibe-flow state set setup.apply
<!-- /vibe:orders -->

<!-- vibe:orders:setup.apply -->
skill=vibe · apply requested setup: instructions, .agents/flow data, baseline spec root, opt-in adapter symlinks · never clobber (diff+ask) · regen rules · accept: requested items present, nothing clobbered · done → vibe-flow state set idle
<!-- /vibe:orders -->

<!-- vibe:orders:strategy.brainstorm -->
skill=vibe · no spec root → /spec setup · delegate superpowers:brainstorming (sonnet) · read hubs, decisions, tensions, lessons · scratch only · accept: direction stated · human gate · approval → vibe-flow state set strategy.spec --confirm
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
skill=vibe · delegate superpowers:verification-before-completion + requesting-code-review + code-reviewer (opus; checks Context rules) · evidence → .vibe/run/flow/evidence/feature-<feature>.md (verdict: passed|gaps_found|human_needed) · accept: verdict set · human gate · ship → vibe-flow state set feature.compound --confirm | fix → feature.impl | drift → feature.plan
<!-- /vibe:orders -->

<!-- vibe:orders:feature.compound -->
skill=vibe · append tagged lesson · promote declared shape changes only · tension notes resolved or carried to PR · vibe-spec promote <feature> --done (no spec: git rm) · regen rules · finishing-a-development-branch (opus) last · accept: lesson, branch done · done → vibe-flow state set idle
<!-- /vibe:orders -->

<!-- vibe:orders:quick.triage -->
skill=vibe · read lessons · defect → superpowers:systematic-debugging (opus, diagnose only) | other → self-scope · ≤3 files, no unknowns; else escalate to feature.design: announce + ask · accept: scope and check named · done → vibe-flow state set quick.fix
<!-- /vibe:orders -->

<!-- vibe:orders:quick.fix -->
skill=vibe · delegate superpowers:test-driven-development (sonnet; bug: reproducing test first) · write src/** (+ optional docs/spec/quick/<slug>.md) · no root spec writes · accept: tests pass in ≤3 files · re-entry: receiving-code-review · done → vibe-flow state set quick.verify
<!-- /vibe:orders -->

<!-- vibe:orders:quick.verify -->
skill=vibe · delegate verification-before-completion + code-reviewer (opus) · evidence → .vibe/run/flow/evidence/quick.md (verdict) · accept: verdict set · lesson? append tagged lessons.md + regen rules · findings → vibe-flow state set quick.fix | else → vibe-flow state set idle
<!-- /vibe:orders -->
