---
type: hub
scope: product
children: [concepts/milestone-spec-workflow.md, concepts/milestone-autonomous-flow.md, concepts/milestone-rust-instruct.md, concepts/milestone-feature-workspaces.md, concepts/milestone-cli-installation.md, concepts/story.md, concepts/how-vibe-works.md, concepts/carrier-model.md, concepts/requirements.md, concepts/product-principles.md, concepts/target-user.md, concepts/non-goals.md, parts/spec/spec.md, parts/flow/flow.md, parts/instruct/instruct.md, parts/cli/cli.md, areas/contracts-schemas.md, areas/installer.md, questions/resolved-questions.md]
updated: 2026-12-04
---

# vibe — Product

Vibe is a thin, CLI-backed layer around the agent harness you already use. One
install sets up the supported hosts. One orchestrator session does the work and
vibe guides it with memory, steering, a gated workflow and isolated tasks.
Agents work from an approved plan, independent checks verify and review the
result, and humans decide at the gates: plan, ship and strategy direction.

Memory keeps durable project and personal knowledge and supports selectable
feature workflows. Flow guides and verifies approved work. Steering supplies
configuration, instructions and relevant lessons to each host. Tasks isolate the
work. The [product milestones](concepts/product-milestones.md) define delivery proof.

## Concepts

- [Story](concepts/story.md) — why vibe exists and what it is
- [How vibe works](concepts/how-vibe-works.md) — the model: one orchestrator, four concerns, trust
- [Carriers and hosts](concepts/carrier-model.md) — files, verbs and hooks; supported hosts
- [Requirements](concepts/requirements.md) — the 14 project-level requirements
- [Product Principles](concepts/product-principles.md) — the 12 product principles
- [Target User](concepts/target-user.md) — who the system is for
- [Non-Goals](concepts/non-goals.md) — what vibe will not be

## Parts

Parts keep their folder names and map to concerns ([D52](decisions/d52-one-product-four-concerns.md)): spec is Memory, flow is Flow, instruct is Steering, cli is Tasks and the front door.

- [spec](parts/spec/spec.md) — durable planning memory
- [flow](parts/flow/flow.md) — the workflow with teeth, its phases and style
- [instruct](parts/instruct/instruct.md) — budgeted instruction injection
- [cli](parts/cli/cli.md) — tasks, shared configuration and the front door

## Areas

- [Contracts](areas/contracts-schemas.md) — versioned schemas and golden fixtures
- [Installer](areas/installer.md) — one POSIX installer script
- Each concern's area note lives in its part hub.

## Questions

- [Resolved Questions](questions/resolved-questions.md) — nine settled product questions

Build order, delivery status and earlier implementation rows live in [plan.md](plan.md).

Milestone [product requirements](concepts/product-milestones.md#milestone-specifications) define observable outcomes.
