---
type: hub
updated: 2026-12-05
---

# Spec

Start with [product.md](product.md): what the product is for and who uses it. Then read [tech.md](tech.md) for architecture and constraints, [design.md](design.md) for design principles, and [plan.md](plan.md) for current direction and delivery.

## What each folder holds

| Folder | Holds |
|---|---|
| `decisions/` | One note per architecture decision, D8 to D56, indexed by [decisions/README.md](decisions/README.md). |
| `concepts/` | Current concepts: architecture, carriers, milestones and [delivered features](concepts/delivered-features.md). |
| `tech/` | Technical contracts and implementation notes, grouped as `cli/`, `spec/`, `instruct/`, `rust/` and `contracts/`. |
| `features/` | In-flight features only: product, tech, design and plan notes per feature. |
| `parts/` | Per-part hubs and feature sequences for `spec/`, `flow/`, `instruct/` and `cli/`. |
| `areas/` | Cross-cutting areas: the installer, its lifecycle, and contracts and schemas. |
| `platform/` | Host surface rules: adapter contract, file layout and layers. |
| `questions/` | Resolved open items and resolved questions. |
| `archive/` | Archived feature material, kept for history. |

## Features are in flight only

`features/` holds only work that has not landed. At compound, a feature's durable facts are promoted into the root spec and the shipped result is recorded in [delivered-features.md](concepts/delivered-features.md). Once the Feature Sequence row in [plan.md](plan.md) says DONE, `vibe-spec check-drift` requires the folder to leave `features/` and move to `archive/` ("compound promotes AND archives"). That archive move is distinct from [D46](decisions/d46-promote-then-delete.md), which covers `docs/superpowers/**`: `vibe-spec promote <feature> --done` deletes those promoted artifacts, and `check-drift --pre-merge` fails while any remain.
