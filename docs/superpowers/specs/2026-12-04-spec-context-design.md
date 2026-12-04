# spec-context — design

## Goal

Make the flow machinery enforce [D56](../../spec/decisions/d56-the-spec-is-context.md):
the spec is context; features read it and conform; only strategy changes rules.

## Context

- Serves: D56; milestone 1, trusted Spec workflow.
- Constrained-by: D12 (orders live in the skill), D15 (content is data), D24 (managed
  blocks), D30 (frozen oracles stay untouched), D46 (promote, then delete).

## Scope

| Owns | Does not own |
|---|---|
| Human gate `strategy.brainstorm>strategy.spec` in the machine and doctrine | Retiring the `check-drift` plan-row rule and its oracle pin (D56 carried clause) |
| Strategy, feature and quick orders in `flow/SKILL.md` | A `vibe-spec validate` rule for the Context section (orders and review cover it) |
| Policy: rules are strategy-owned | Dynamic idle inject that hides strategy without a spec root |
| `check-drift --pre-merge` fails on `questions/tension-*.md` | The legacy `spec/scripts/check-drift.sh` twin |
| Spec skill text: wrap-up, no-spec mode, fallback Context | A writer command for the no-spec lessons block |
| AGENTS.md template and managed block: third gate, no-spec lessons | |

## Approach

1. **Machine** (`flow/state-machine.json`). Add the gate
   `strategy.brainstorm>strategy.spec`: "human approves direction". `strategy.brainstorm`
   reads the four hubs, `decisions/README.md` and `questions/` besides lessons.
   `feature.compound` stops listing `product.md`, `design.md` and `plan.md` as writes;
   it keeps `tech.md` (declared shape changes) and lessons, and adds `AGENTS.md#vibe:lessons`.
2. **Orders and doctrine** (`flow/SKILL.md`). Doctrine and Contract name three gates.
   - `strategy.brainstorm`: read hubs, decisions index, open tension notes and lessons;
     no spec root → offer `/spec setup`, go idle; human gate before `strategy.spec`.
   - `strategy.spec`: resolve or carry each tension note; rules change here only.
   - `feature.design`: design carries `## Context` (`Serves:`, `Constrained-by:`, or
     `none` without a spec root); a rule conflict → conform or write
     `docs/spec/questions/tension-<slug>.md`; never edit rules.
   - `feature.plan`: show Context and tension notes at the gate.
   - `feature.verify`: review checks conformance to the cited rules.
   - `feature.compound`: promote only declared shape changes; tension notes resolved or
     carried to the PR body, then deleted; no spec root → `git rm` the
     `docs/superpowers/` artifacts and append the lesson to the `vibe:lessons` block.
   - `quick.verify`: lesson target follows the same no-spec rule.
3. **Policy** (`flow/content/policy.json`). Root hubs: `feature.compound` changes from
   allow to warn ("only declared shape changes; rules are strategy-owned, D56").
   New rule `spec-rules-docs-spec` on `docs/spec/decisions/*`: allow in `strategy.spec`
   and `setup.apply`, warn otherwise with the tension-note hint. Twelve rules.
   Regenerate the `vibe:rules` block.
4. **check-drift** (`crates/vibe-spec/src/drift.rs`). Each `questions/tension-*.md`
   is a finding: warning normally, error with `--pre-merge`.
5. **Spec skill.** `spec/SKILL.md` (≤1400 words): no spec root routes with
   `Context: none`; wrap-up promotes declared shape changes only and the root row is
   fallback-only. `spec/feature.md` step 1 records Context and raises tension notes.
6. **AGENTS.md.** Template and this repo's managed block stay byte-identical: three
   gates; a flow-only install keeps lessons in a hand-appended
   `<!-- vibe:lessons -->` … `<!-- /vibe:lessons -->` section.

## Shape changes (promote at compound)

- Flow has three human gates; the third approves strategy direction.
- `check-drift --pre-merge` fails on an open spec tension note.

## Risks

- Frozen oracles and the parity corpus carry their own machine and policy copies; the
  live files change, the corpus trees do not.
- Policy and machine counts are pinned in Rust tests; update the pins with the change.
