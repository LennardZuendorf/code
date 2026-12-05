---
type: hub
scope: technical
children: [tech/milestone-spec-feature-contract.md, tech/milestone-flow-runner-contract.md, tech/milestone-instruct-provider-contract.md, tech/milestone-workspace-contract.md, tech/milestone-install-contract.md, tech/contracts.md, tech/rust.md, tech/instruct.md, tech/spec.md, tech/cli.md, tech/flow-review.md]
updated: 2026-12-04
---

# vibe — Technical Architecture

Vibe is one product with four concerns, kept apart by narrow interfaces
([D52](decisions/d52-one-product-four-concerns.md)); part and tech notes say
"tool" for "concern". Memory (spec) owns documents, feature artifact backends and
validation. Flow owns execution state, scoped authority, evidence and the human
approval edges. Steering (instruct) owns layered, budgeted instruction
composition and managed lesson projection. Tasks (cli) own isolated working
copies. Host adapters carry all four.

One orchestrator session does the work and Flow guides it
([D53](decisions/d53-one-orchestrator-session-guided.md)). Flow starts a process
itself only for an independent check.

The product ships as one `vibe` binary on one release train, installed by the
POSIX `install.sh` bootstrapper and wired into each agent by `vibe install`, with
one embedded plugin payload per agent family
([D52](decisions/d52-one-product-four-concerns.md), [installer](areas/installer.md)).
The `vibe` crate is the only crate that embeds `vibe-spec` and `vibe-flow`; core
depends on neither. Shell and JS fallbacks remain until their replacements are proven. Delivery status lives
in [plan.md](plan.md) and the [product milestones](concepts/product-milestones.md).

## Concepts

- [Design Philosophy](concepts/design-philosophy.md) — ten architecture principles
- [Architecture Overview](concepts/architecture-overview.md) — the component graph
- [Contracts](concepts/cross-tool-contracts.md) — four versioned contracts
- [Engine Module Boundaries](concepts/engine-module-boundaries.md) — the core crate and its limits
- [Risks & Mitigations](concepts/risks-and-mitigations.md) — risk table

## Platform

- [Layers](platform/layers.md) — what each layer owns
- [File Layout](platform/file-layout.md) — repo tree and what a target repo receives
- [Adapter Contract](platform/adapter-contract.md) — hooks per platform and shim discovery

## Contracts per part

- [Spec Framework Contract](parts/spec/concepts/spec-framework-contract.md)
- [Vibe Flow Contract](parts/flow/concepts/flow-contract.md)
- [Instruct Contract](parts/instruct/concepts/instruct-contract.md)
- [Front Door (v0.5)](parts/cli/concepts/front-door.md)

## Branch Documents

| Document | Covers |
|---|---|
| [tech-contracts.md](tech/contracts.md) | Payload, marker grammar, provider manifest, spec JSON — schemas, examples, exit codes, versioning. |
| [tech-rust.md](tech/rust.md) | Workspace, crates, shim discovery, oracles and parity, TUI, signals, distribution, CI. |
| [tech-instruct.md](tech/instruct.md) | Tiers, budgets, block format, lints, sources and sync, platform file targets. |
| [tech-spec.md](tech/spec.md) | Root discovery, migration, OpenSpec interchange, strictness, subagents, hooks. |
| [tech-cli.md](tech/cli.md) | The `vibe` front door (v0.5): dispatcher, repo and workspace registries, task workspaces, global spec space, global blocks. |

## Features

Feature inventory and delivery status live in [plan.md](plan.md)'s Feature
Sequence — the single place cross-feature order is stated. This document
describes the architecture those features build, not their status.

Milestone [technical contracts](concepts/product-milestones.md#milestone-specifications) define ownership and verification boundaries.
