---
name: vibe
description: >-
  Use this ALWAYS as the entry point in a repo managed by vibe: invoke it BEFORE reading files,
  planning, answering design questions, or writing code. It owns the cursor and the precedence and
  loads the one capability skill the request needs. Trigger on any request to build, add, fix,
  refactor, review, verify or plan; on "set up vibe", "repair the harness" or "what next"; on any
  /flow command, any vibe-flow state, or a live .vibe cursor. NOT for code explanation with no
  change planned.
user-invocable: true
argument-hint: "[spec|flow|review|task]"
allowed-tools: Read, Edit, Write, Bash
compatibility: Requires bash + jq. macOS and Linux.
metadata:
  author: lennarddib
  version: "3.0"
---

# vibe

## What this is

vibe is a workflow harness for coding agents. One cursor decides where the work is, and four
capability skills carry it: `spec`, `flow`, `review` and `task`. This skill is the entry point.
It owns the cursor, states the precedence, and points at the one capability skill the request
needs. Load that skill after this one, never instead of it.

<SUBAGENT-STOP>
If you were dispatched as a subagent for a specific task, skip this skill. Your dispatch prompt
holds your orders.
</SUBAGENT-STOP>

## The Rule

1. Invoke this skill before you read files, plan, answer "how should X be built", or write code —
   in any permission mode, including for a one-line fix or a typo.
2. Classify the work with the table below and announce the route in one line.
3. Load that capability skill and follow it. This skill does not restate its rules.
4. If the request spans two rows, load both: `spec` before `flow`, `flow` before `review`.
5. No spec root is a supported state, not an error: say "spec-less", keep the work repo-local,
   and offer `vibe spec init` once.

## Which skill loads when

| The work | Load | It owns |
|---|---|---|
| Requirements, rules, decisions, milestones, strategy, a feature design or plan, any edit under the spec root or `docs/superpowers/` | `spec` | the spec layer and its routing table (`strategy.md`, `feature.md`) |
| Running the arc — setup, strategy, feature, quick, verify, compound — or reading/moving the cursor | `flow` | the cursor, the state machine, the gates and the per-turn orders |
| Reviewing or verifying a change: the rubric, the three stages, the verdict | `review` | the review contract, severity and the evidence rule |
| Work that spans repositories or needs its own folder, branch and cursor | `task` | task workspaces and their five verbs |

`spec` and `flow` are not alternatives. `flow` sequences the work and hands its spec states to
`spec`; `spec` decides what the rules are, `flow` decides when they are written. `review` is
called by `flow`'s verify state, and can also be loaded directly to review a change outside a
flow. `task` wraps a flow in a workspace; it does not replace it.

## Red Flags

| Thought | Reality |
|---|---|
| "Too small for a skill" | Small work routes too. One-line fixes and typos included. |
| "I'll read the file first" | Route first. This skill tells you which files matter. |
| "I know which skill I need" | Then naming it costs one line. The cursor may disagree. |
| "I'll load `spec` directly, it's a spec change" | `vibe` owns routing. Load it, then `spec`. |
| "The user only asked a question" | "How should we build X" is design, not a question. |

<!-- vibe:route -->
vibe is the entry point for any change in this repository. Invoke `vibe` before you read files,
plan, answer "how should X be built", or write code. It owns the cursor and the precedence, and
it loads the one capability skill the request needs: `spec` for requirements, rules, decisions,
milestones and feature design or plans; `flow` for states, gates and transitions; `review` for
reviewing or verifying a change; `task` for multi-repository work in its own workspace. Load the
root first, then the capability skill it names. A one-line fix and a "quick question" route the
same way.
<!-- /vibe:route -->