---
type: feature-product
feature: spec-less-mode
sibling: tech.md
parent: ../../product.md
updated: 2026-12-04
---

# Feature: Spec-less Mode — Product

A repository that does not keep a vibe spec is usable with the flow. Today setup treats a
missing spec root as work to finish: it tells the agent to create one. In a cloud container
there is no global store to borrow one from, so every foreign repository looks like a setup
failure. This feature makes "no spec root" an explicit, recorded mode instead of a silent
fallback, and narrows what the flow offers there.

**Parent:** [../../product.md](../../product.md)
**Architecture:** [tech.md](tech.md)
**Plan:** [plan.md](plan.md)

---

## Scope

| | |
|---|---|
| **Owns** | `crates/vibe/src/repoinit.rs`, `crates/vibe/src/localstate.rs`, `crates/vibe-flow/src/orders.rs`, `crates/vibe-flow/src/machine.rs`, `crates/vibe-flow/src/agents_md.rs`, the matching tests, `docs/spec/features/spec-less-mode/**`, and the `spec-less-mode` row in `docs/spec/plan.md`; the `spec-less` note in `cmd/doctor.rs` and the `specMode` key-drop in `cmd/uninstall.rs` are coordinated edits inside `plugin-defaults`' files (SF14: one owner per path), as are the spec-less clauses in the shared flow/spec prose and machine data |
| **Does not own** | Creating or migrating a spec root, global spec storage, the spec skill's authoring guides, flow policy verdicts, or any other feature's files |

---

## Requirements

### Requirement: Setup records spec-less mode (R1)

When setup runs in a repository with no spec root, it MUST record `"specMode": "spec-less"` in
`.vibe/spec.json`, preserving every other key. It MUST NOT create a spec root. A repository
with a spec root MUST NOT be marked spec-less.

#### Scenario: a foreign repository is set up

- **Given** a git repository with no `docs/spec/`, `.spec/`, or config `root` <!-- literal -->
- **When** `vibe install --local` runs
- **Then** `.vibe/spec.json` contains `"specMode": "spec-less"`
- **And** no spec root is created

#### Scenario: existing configuration survives

- **Given** `.vibe/spec.json` holds `{"featureLayer": "vibe"}`
- **When** setup records spec-less mode
- **Then** `featureLayer` is unchanged

### Requirement: Routing offers only reachable flows (R2)

At `idle` in a spec-less repository, the orders MUST offer `setup.detect` and `quick.triage`
only. They MUST NOT offer `strategy.brainstorm` or `feature.design`. A repository with a spec
root keeps today's full routing, even if a stale marker remains.

#### Scenario: idle in a spec-less repository

- **Given** `.vibe/spec.json` records `"specMode": "spec-less"`
- **And** there is no spec root
- **When** `vibe flow orders` runs
- **Then** the line names `setup.detect` and `quick.triage`
- **And** it does not name any `strategy.*` or `feature.*` state

#### Scenario: a spec root wins over a stale marker

- **Given** the same marker and a `docs/spec/` directory
- **When** `vibe flow orders` runs
- **Then** the full idle routing is unchanged

### Requirement: Doctor reports spec-less as supported (R3)

`vibe doctor` MUST report a repository with no spec root as a note naming the available
flows, and MUST exit 0. Missing a spec root alone MUST NOT be a failure.

#### Scenario: doctor on a spec-less repository

- **Given** a repository with no spec root
- **When** `vibe doctor --local <repo>` runs
- **Then** it prints one `spec-less` note naming setup and quick
- **And** it exits 0

#### Scenario: a broken config is an error, not spec-less

- **Given** `.vibe/spec.json` is not JSON, or its `root` names no directory
- **When** `vibe doctor --local <repo>` runs
- **Then** it prints one `spec-root` failure and exits 1
- **And** it never reports the repository as spec-less

### Requirement: The shipped prose states the mode (R4)

The flow skill and the spec skill's setup reference MUST say that spec-less is supported, which
states are reachable, where evidence goes, and that `vibe spec init` ends the mode. They MUST
NOT tell setup to create a baseline spec root unasked.

#### Scenario: an agent reads setup

- **Given** the shipped `vibe` skill
- **When** an agent reads `## setup`
- **Then** it sees that a spec root is created only when the user asked
- **And** it sees that the absence is recorded as spec-less mode

### Requirement: The mode is visible in the rules block (R5)

A flow-only rendered `AGENTS.md` block MUST carry a short spec-less section when the repository
has no spec root, naming the available flows and `vibe spec init` as the exit. With a root the
block MUST be unchanged.

#### Scenario: rendering rules for a spec-less repository

- **Given** a repository with no spec root
- **When** `vibe-flow render agents-md` runs
- **Then** the block names spec-less mode and the setup/quick flows
