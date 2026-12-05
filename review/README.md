# Independent review

> **For humans.** This README describes the capability. Agents that act as reviewers or
> verifiers read [SKILL.md](SKILL.md) — the skill the engine slices into every brief.

`vibe-flow review` reviews a change independently of the agent that wrote it. It runs in an
isolated scratch copy, spawns headless reviewer agents against a fixed branch point, verifies
every finding with a fresh agent, and derives one verdict. It never moves the flow cursor and
never writes source.

The normative design is [docs/spec/tech/flow-review.md](../docs/spec/tech/flow-review.md).

## Commands

```bash
vibe-flow review [--host <id>] [--base <ref>] [--worktree <path>]... \
                 [--feature <name>] [--record] [--continue]
vibe-flow review start [same flags]
vibe-flow review fetch <run_id> [--wait <seconds>]
vibe-flow review dismiss <finding_id>... [--feature <name>]
```

`vibe review …` is the optional front door in the `vibe` binary; it execs `vibe-flow review`
unchanged and relays its exit code. `start` prints the run id and returns; `fetch` polls
`status.json` for up to 120 seconds. `--record` writes the verdict into the flow evidence
receipt (`evidence/feature-<feature>.md` or `quick.md`) so the Stop gate can bind to it.

## The three stages

| Stage | Question | Input |
|---|---|---|
| S-1 | Does the change meet the feature's requirement? | The requirement resolved through `vibe-spec` |
| S-2 | Does each worktree's change contain defects? | The diff against the branch point, per worktree |
| S-3 | Do the worktrees still agree on shared contracts? | The S-1 and S-2 stage reports, as data |

S-3 is skipped for a single worktree. S-1 is skipped when the review has no feature, or when
requirements cannot be resolved and the settings allow that skip. A stage that cannot run is
`could_not_run`, never "nothing found". Each finding then gets a fresh verifier answering
`confirmed`, `rejected` or `disputed`; rejected findings leave the report, and an unverified
finding is `disputed`.

The reviewer and verifier instructions — roles, stage definitions, the severity rubric and the
JSON answer contract — live in [SKILL.md](SKILL.md). The engine embeds that file at build time
(`include_str!`) and slices the `<!-- vibe:review:* -->` fences when it builds a brief; it does
not keep a second copy. That is why the skill ships with the binary and why a missing or empty
fence is a build/test failure rather than an empty prompt.

## Run store

Every run lives under `.vibe/run/flow/reviews/<run>/`:

| Path | Contents |
|---|---|
| `status.json` | Live run state, read by `fetch` |
| `stages/` | One immutable report per stage |
| `latest.json` | The latest stage/finding snapshot |
| `report.md` | The human-readable report |
| `verdict.json` | One line `{"verdict","candidate"}` for every closed run |
| `run.lock` | The per-run lock (never the runtime lock) |

Per-feature dismissals live beside the runs as `dismissed-<feature>.json`. Run ids are
`rev-<12 hex of candidate>-<n>`. The candidate digest skips nested Git repositories,
`.vibe/run/flow` and `target`; a stale digest makes the run `human_needed`.

## Verdicts and exit codes

The verdict is a pure function of what the run observed (`review/gate.rs`); no caller supplies
it.

| Exit | Meaning |
|---|---|
| `0` | `passed`: current, complete and clean |
| `1` | `gaps_found`: a confirmed, non-pre-existing, unacknowledged finding in a blocking tier |
| `2` | Usage error |
| `3` | `human_needed`, or the run is stale, incomplete or failed |

`human_needed` also covers a pending finding, a stage that could not run, or a requirement only
a human can settle. Exit codes are pinned in `contracts/exit-codes.json` and the result shape
in `contracts/review.schema.json`.

## Settings

The global `review` object in `<store>/store.json` sets the defaults; a `review` key in
`vibe.json` read at the branch point may tighten them (blocking tiers, extra rubric checks,
instruction files, sensitive paths). Loosening is ignored and reported in `settings_ignored`.
