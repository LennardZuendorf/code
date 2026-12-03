---
type: feature-tech
feature: spec-less-mode
sibling: product.md
parent: ../../tech.md
updated: 2026-12-03
---

# Feature: Spec-less Mode — Tech

**Parent:** [../../tech.md](../../tech.md)
**Requirements:** [product.md](product.md)
**Plan:** [plan.md](plan.md)

## Files

| Path | Change |
|---|---|
| `crates/vibe-spec/src/root.rs` | `SPEC_MODE` / `SPEC_LESS` constants and `spec_mode(project)` |
| `crates/vibe/src/repoinit.rs` | plan the marker when discovery finds no root; note the mode |
| `crates/vibe/src/localstate.rs` | a `spec-mode` record so uninstall reverses what install wrote |
| `crates/vibe/src/cmd/uninstall.rs` | drop the key, or the file when install created it |
| `crates/vibe/src/cmd/doctor.rs` | one `spec-less` note; severity `note` leaves exit 0 |
| `crates/vibe-flow/src/orders.rs` | idle uses `injectSpecLess` when the marker is live |
| `crates/vibe-flow/src/machine.rs` | `inject_spec_less(state)` lookup |
| `crates/vibe-flow/src/agents_md.rs` | a spec-less section in the flow block |
| `flow/state-machine.json` | idle `injectSpecLess` text |
| `flow/SKILL.md` | the spec-less clauses in `## setup`, `## strategy`, `## feature`, `## quick` and the orders |
| `spec/SKILL.md`, `spec/README.md`, `spec/reference/setup.md` | setup no longer seeds unasked |

## Contract

`.vibe/spec.json` gains one top-level key:

```json
{"specMode": "spec-less"}
```

- The key is meaningful only while discovery finds no spec root. `docs/spec/`, `.spec/`, or a <!-- literal -->
  config `root` wins; a stale marker is inert.
- Any other value is ignored, like an absent key. Routing, the rendered block and doctor
  follow discovery, so an unrecorded absence is spec-less too; the marker records the choice
  setup made.
- `vibe-spec root`'s discovery stays the single authority for "has a root". No second walk is
  invented on the `vibe` side.
- `vibe-flow` cannot depend on `vibe-spec`, so it repeats the two root-directory checks and the
  config `root` check locally. The marker itself is never read by routing: discovery is.

## Implementation detail

Setup (`repoinit::plan`) writes the marker through the existing `guard_target` path, merges an
existing JSON object rather than replacing it, and plans one `spec-mode` record:
`created` distinguishes "install made the file" from "install added a key". Uninstall removes
the key; when install created the file and no other key remains, it removes the file.

Idle routing is data: `orders_text` selects `states.idle.injectSpecLess` when `spec_less`
holds, else the existing `inject`. That keeps the non-spec-less bytes identical to the
oracle. The spec-less line is:

```text
state=idle · no active flow · spec-less (no spec root) · pick a flow → vibe-flow state set {setup.detect | quick.triage} · strategy/feature need: vibe spec init
```

Doctor computes the mode from the same marker plus discovery, so it never reports a root it
does not have, and reports a note rather than a failure. The flow's rendered block adds:

```text
## Spec mode
This repository is spec-less (`"specMode": "spec-less"`). Setup and quick flows work here;
strategy and feature need a spec root (`vibe spec init`).
```

## Risks

- **Stale marker after `vibe spec init`.** Root presence wins everywhere, so the marker cannot
  hide a real root. `vibe spec init` does not rewrite `.vibe/spec.json`; that keeps the init
  transaction untouched.
- **A global store on a local machine.** If it is reachable through `VIBE_SPEC_ROOT` or a
  config `root`, discovery finds it and the repository is not spec-less. An unreachable store
  is no root for strategy either, so setup does not pretend one exists.
- **Uninstall of a user-owned config.** The `spec-mode` record removes only the key; a file
  that existed before install stays.
