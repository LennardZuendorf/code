# Strategy layer — the project's context

The spec root (`<root>`; `vibe-spec root` prints it) is **context**, not a backlog. It records what an agent needs to change the code in line with the project's goals: the architectural shape, requirements, concepts and principles, and the long-horizon lifecycle milestones that keep work from heading the wrong way. This is context-driven engineering. Features are delivered plan-driven against this context; a feature reads the spec and is checked against it, and **never changes it** (D56). Feature-level detail lives in the feature layer: by default `docs/superpowers/specs/` and `docs/superpowers/plans/`; on a fallback trigger, `<root>/features/<feature>/` ([feature.md](feature.md)).

Config: spec reference/setup.md § Config.

Wrap-up: spec SKILL.md § Wrap-up.

## Rules and description

| Kind | Holds | Written by |
|---|---|---|
| **Rules** | Principles, requirements, decisions, milestones | Strategy only (and setup) |
| **Description of the code** | Architecture shape, contracts, components | Strategy; compound writes only the shape changes the approved design declared |

Rules constrain the next change. A feature that conflicts with a rule conforms, or raises a spec tension (below). Description follows the code: when the merged code changes the shape, the description changes with it. CODE IS TRUTH.

## What lives at root

| File | Purpose | Lifetime |
|---|---|---|
| `product.md` | Story, requirements, principles, milestones | Persistent |
| `tech.md` | Architecture shape, stack, principles, contracts | Persistent |
| `design.md` | Cross-cutting design language, UX principles, interaction conventions | Persistent |
| `plan.md` | Lifecycle milestones with completion evidence, current focus | Persistent file, current content |
| `lessons.md` | Mistakes and rules — read at session start | Persistent, append-only |
| `product-{topic}.md` | Topic doc: cross-cutting product (design system, conventions) | Persistent |
| `tech-{topic}.md` | Topic doc: cross-cutting tech (infra, observability, deployment) | Persistent |
| `plan-{topic}.md` | Topic doc: cross-cutting sub-plan when main `plan.md` grows large | Persistent |

**Root `product.md` / `tech.md`:** stay high-level. Boundary: [SKILL.md](SKILL.md) § Layers (Rule 2). The root holds milestones, never a per-feature status table or an item backlog; feature status comes from the feature layer (`vibe-spec feature status`), and an external tracker holds the backlog.

## When to edit

| Artifact | Edit in | Trigger |
|---|---|---|
| Rules | Strategy session | The human changes direction; a spec tension waits; a milestone closes; a periodic review distils lessons into principles or decisions |
| Description of the code | Strategy session, or compound for declared shape changes | Merged code changed the shape; `vibe-spec check-drift` reports drift |
| Feature design and plan | Feature design and plan | A new feature; verify routes a gap back to plan. Frozen during implementation |
| `lessons.md` | Wrap-up, quick verify, strategy | A durable mistake surfaced |

A strategy session starts from the current direction: read the four hubs, the decisions index, open tension notes and the lessons added since the last review. The human approves the direction before rules change.

## Spec tension

A feature never edits a rule. When its design conflicts with one, write `<root>/questions/tension-<slug>.md` (`type: question`; `check-drift` tracks it, no hub link needed): the rule, the conflict, the options. The note is **branch-local**. Before a pull request, strategy resolves it, or its text moves into the PR description or an issue; then delete the note. `vibe-spec check-drift --pre-merge` fails while a tension note remains.

## No spec root

A repo without a spec root is a normal mode. Feature and quick work run with `Context: none` and read whatever context the repo has (README, `AGENTS.md`). Strategy needs `/spec setup` first. Lessons go to a `## Lessons` section after the managed block of `AGENTS.md`.

## Writing order

```
Step 1: product.md     — story / requirements / principles / milestones. Stay high-level.
        tech.md        — architecture shape / stack / contracts. Stay high-level.
        design.md      — shared UX/design language. Stay high-level.

Step 2: Topic docs, cross-cutting only — when a concern truly spans every feature:
        product-{topic}.md
        tech-{topic}.md

Step 3: plan.md        — milestones with completion evidence, current focus
```

**Order matters.** Root entrypoints constrain everything. Feature work happens in the feature layer, outside this writing order: superpowers specs and plans by default; fallback folders per feature.md. Write topic docs last, and only for a **real** cross-cutting concern, never an anticipated one. Write windows (which state may write which file) are in the rendered `vibe:rules` block of `AGENTS.md`.

Shape the product direction with `superpowers:brainstorming` before writing root specs when it is installed and `suggest` is not false. Give it the root `product.md` and `tech.md` templates as the format constraint, and get your human partner's yes first.

Templates: [product](reference/templates/product.md), [tech](reference/templates/tech.md), [plan](reference/templates/plan.md), [feature-plan](reference/templates/feature-plan.md).

## Topic doc vs feature folder

When content does not fit in root entrypoints, apply the routing in [SKILL.md](SKILL.md) § Routing and the layer rules in § Layers. Put it in the feature layer. Extract to a topic doc only when a concern spans every feature.

## Product vs Tech — the hard line

**Product specs** describe WHAT the user experiences and WHY:

```markdown
# GOOD (product)
Search results appear in cards showing title, two-line excerpt, and relevance score.
Users can filter by date range and content type.

# BAD (product) — tech leaking in
Use SearchResultCard component with props: title, excerpt, score.
Implement with React.memo for performance.
```

**Tech specs** describe HOW to build it:

```markdown
# GOOD (tech)
SearchResultCard component:
  interface Props { title: string; excerpt: string; score: number }
  Located at src/components/SearchResultCard.tsx

# BAD (tech) — product leaking in
The search results should feel snappy and intuitive for the user.
```

The only sanctioned exception: **design-system** docs. Design tokens, component patterns, and visual language are inherently cross-cutting. `#00b054` is simultaneously brand identity (product) and a hex value (tech). Files with `design` scope may contain both.

Full guides: [reference/product.md](reference/product.md), [reference/tech.md](reference/tech.md).

## Plans and sub-plans

**Two-tier planning:** root `plan.md` = lifecycle milestones, their completion evidence and gates, current focus. The feature layer's plan = tasks or unit tables (`<feature>/n`), **same-feature** dependencies, verification. Never copy feature tasks or feature status into the root plan.

Unit IDs are `<feature>/n` — assigned once, never renumbered on reorder (add a new `<feature>/n` for new work). Cite in commits and tests during `impl`.

`plan-{topic}.md` is for genuinely **cross-cutting** plans that don't belong to one feature (e.g. a migration touching every feature). Rare. Prefer feature-scoped plans.

Guide: [reference/plan.md](reference/plan.md).

## Lessons

`lessons.md` is the self-improvement log. It records implementation mistakes so they do not repeat. Append only. Read it at session start.

**Never edit during implementation.** Capture mid-flight thoughts elsewhere. Promote them to lessons at wrap-up, as pattern + rule.

### Format

```markdown
### <Short description of the mistake>
**Pattern:** <What went wrong and why>
**Rule:** <The concrete rule that prevents it from happening again>
**Tags:** <tag>, <tag>
**Date:** YYYY-MM-DD
```

`**Tags:**` is a comma-separated list; `vibe-spec lessons-for <tag>` matches whole tags and `vibe-spec validate` warns (SF16) on an entry without the line. Add `**Pinned-by:** <the check that enforces the rule>` as a fifth line only when a test or gate enforces it; pinned entries sort first in the active-rules digest.

**Be specific.** "Be more careful" is not a lesson.

**Prune when stale.** Delete a lesson that references code that no longer exists.

## Promotion from feature layer (wrap-up)

At wrap-up, promote only **declared shape changes**: the architecture, contract or component changes the approved design named. They update the description of the code in root `tech.md` (or a topic doc `tech-{topic}.md`). Rules never promote from a feature; a rule change is a strategy session. Feature-specific detail does **not** merge. Never read `archive/` for active work (CODE IS TRUTH).

Wrap-up: spec SKILL.md § Wrap-up.

**How to mark promotable blocks** in feature `tech.md`: wrap sections in `<!-- merge -->` … `<!-- /merge -->` on their own lines; `vibe-spec promote <feature>` appends them to root `tech.md`.

**What promotes:** a new component, contract or file layout the merged code now has. **What does not:** a new principle, requirement or decision (raise a spec tension instead), file-specific exit codes, one hook's matcher list, feature-only file paths.

## Deep dives and validation

- **Product writing:** [reference/product.md](reference/product.md)
- **Tech writing:** [reference/tech.md](reference/tech.md)
- **Plan writing:** [reference/plan.md](reference/plan.md)

After editing root or topic docs, run `vibe-spec validate`.

Feature work: [feature.md](feature.md).
