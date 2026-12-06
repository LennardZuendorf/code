---
type: feature-plan
feature: spec-less-mode
sibling: tech.md
parent: ../../plan.md
updated: 2026-12-04
---

# Feature: Spec-less Mode — Plan

Four units. Every behavioural claim starts as a failing test; the prose unit is checked by the
skills suite and by the marker-driven render test.

**Parent:** [../../plan.md](../../plan.md)
**Requirements:** [product.md](product.md)
**Architecture:** [tech.md](tech.md)

## Requirements Trace

| Requirement | Units |
|---|---|
| R1 | spec-less-mode/1 |
| R2 | spec-less-mode/2 |
| R3 | spec-less-mode/3 |
| R4 | spec-less-mode/4 |
| R5 | spec-less-mode/4 |

## Units

| ID | Summary | Depends | Verification |
|---|---|---|---|
| spec-less-mode/1 | Record the mode in `.vibe/spec.json` from setup; reverse it on uninstall (R1) | — | `cargo test -p vibe --test cmd_install_local` |
| spec-less-mode/2 | Idle orders select only setup and quick when the marker is live (R2) | spec-less-mode/1 | `cargo test -p vibe-flow --test cli` |
| spec-less-mode/3 | Doctor reports the mode as a note and exits 0 (R3) | spec-less-mode/1 | `cargo test -p vibe --test cmd_doctor` |
| spec-less-mode/4 | Rules block and shipped prose state the mode and the exit (R4, R5) | spec-less-mode/1 | `cargo test -p vibe-flow --test cli`; `bash tests/skills/run.sh` |

## Unit detail

### spec-less-mode/1

- Red: `vibe install --local` in a bare git repo writes no marker; the old note says to run
  `vibe spec init`.
- Green: the marker is written, `featureLayer` survives, a root suppresses it, a second run is
  a no-op, and uninstall restores the tree.

### spec-less-mode/2

- Red: idle orders in a marked repo still name `strategy.brainstorm` and `feature.design`.
- Green: only `setup.detect` and `quick.triage`; the unmarked and rooted cases keep the old
  bytes.

### spec-less-mode/3

- Red: `vibe doctor --local` has no `spec-less` finding.
- Green: one `note` finding, exit 0, and no finding once a root exists; a malformed config
  or a config `root` naming no directory is a `spec-root` failure, never a note.

### spec-less-mode/4

- Red: the rendered flow block has no spec-less section; `## setup` still demands a baseline
  root.
- Green: the block and the skill prose name the mode, its flows, evidence destination, and
  `vibe spec init` as the exit.
