---
type: feature-plan
feature: tooling-manifest
sibling: tech.md
parent: ../../plan.md
updated: 2026-12-07
---

# Feature: Tooling Manifest — Implementation Plan

Six units in three reviewable branches. Unit 1 is the design; units 2–4 are the
stack's base branch (`feat/tooling-manifest`); unit 5 stacks the dialogue on
top; unit 6 stacks the documentation. Every unit starts with the failing check
that decides it.

**Parent:** [../../plan.md](../../plan.md)
**Requirements:** [product.md](product.md)
**Architecture:** [tech.md](tech.md)

**Feature gate:** none in the F1–F25 sequence — branch work on top of the v0.5
installer.

---

## Unit Status

| Unit | Status | Note |
|---|---|---|
| tooling-manifest/1 | DONE | product, tech, plan, plan.md row, issue #195 |
| tooling-manifest/2 | DONE | `tooling.rs`: table, `evaluate`, `installed_ids`, unit tests |
| tooling-manifest/3 | DONE | `install`: union of the selected harnesses, per-item report, required-missing failure, `--only` |
| tooling-manifest/4 | DONE | `doctor`: manifest table and findings from the same `evaluate`; consistency test |
| tooling-manifest/5 | DONE | dialogue + `--yes` / `--scope`; interactive-vs-`--yes` tree test |
| tooling-manifest/6 | DONE | README lead, `docs/spec/areas/installer.md`, skills drift case |

---

## Requirements Trace

| ID | Requirement | Units |
|---|---|---|
| R1 | one declared dependency surface | 2, 6 |
| R2 | union of the detected harnesses, per-item report | 3 |
| R3 | doctor reads the same verdict | 4 |
| R4 | no green half-install | 3, 4 |
| R5 | dialogue asks what and where; flags answer the same | 5 |
| R6 | README leads with the shortest path | 6 |

---

## Units

### tooling-manifest/1 — spec

Product, tech, this plan, and the `tooling-manifest` row in `docs/spec/plan.md`.
**Verify:** `vibe-spec validate --strict` — 0 errors, 0 warnings.

### tooling-manifest/2 — the manifest and the verdict

`crates/vibe/src/tooling.rs`. **Red first:** a unit test enumerates `ITEMS`,
rejects duplicate ids and empty host lists, and pins `evaluate`'s four outcomes
against a fabricated `State`, a `Paths` and a fake `PATH`; it fails before the
module exists. **Verify:** `cargo test -p vibe --lib tooling`.

### tooling-manifest/3 — install

`Outcome.tooling`, the renderer block, the install wiring, `--only`, and the
required-missing failure. **Red first:** `cmd_tooling.rs`'s
`claude_only_container_reports_every_item` fails on the current tree (no
`tooling` line). Existing install/plugin tests must stay green.
**Verify:** `cargo test -p vibe --test cmd_tooling --test cmd_install
--test plugin_extras --test cmd_install_local`.

### tooling-manifest/4 — doctor

The manifest rows in the text and rich reports, the `tooling` JSON array and
the `tool-missing` findings. **Red first:** `doctor_matches_install_per_item`
compares the install report with `doctor --json` and fails until doctor reads
the manifest. **Verify:** `cargo test -p vibe --test cmd_tooling
--test cmd_doctor`.

### tooling-manifest/5 — the dialogue

`--yes`, `--scope=repo|user|global`, the two prompts, and the test that runs
both paths and compares the trees. **Red first:**
`yes_and_interactive_defaults_produce_the_same_tree` (the interactive run
ignores stdin before this unit). **Verify:** the same test file, plus
`readme_recipe` once unit 6 lands.

### tooling-manifest/6 — documentation

The README lead and recipe, `docs/spec/areas/installer.md`, and
`tests/skills/cases/tooling-manifest.sh` (the drift case).
**Verify:** `bash tests/skills/run.sh`, `cargo test -p vibe --test
readme_recipe`, `vibe-spec validate --strict`.
