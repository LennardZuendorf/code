---
type: feature-plan
feature: plugin-defaults
sibling: tech.md
parent: ../../plan.md
updated: 2026-12-03
---

# Feature: Plugin Defaults — Implementation Plan

Seven units. The plan-level argv tests are written first and must fail against
the current tree before the adapter exists; each later unit adds its own failing
assertion first. Every unit is offline: the tests compare argv arrays, and only a
real `vibe install` runs them.

**Parent:** [../../plan.md](../../plan.md)
**Requirements:** [product.md](product.md)
**Architecture:** [tech.md](tech.md)

**Feature gate:** none in the F1–F25 sequence.

---

## Unit Status

| Unit | Status | Note |
|---|---|---|
| plugin-defaults/1 | DONE | product, tech, plan, `plan.md` row |
| plugin-defaults/2 | DONE | `plugins.install` in `store.json`; set, empty array and wrong type pinned |
| plugin-defaults/3 | DONE | `owned.extra_plugins` plus `OwnedEdit::ExtraPlugins`; schema and contract fixture updated |
| plugin-defaults/4 | DONE | red: 9 of 11 argv assertions failed; `adapters/marketplace.rs` green |
| plugin-defaults/5 | DONE | `--plugin` / `--no-plugins`, precedence, three end-to-end install tests |
| plugin-defaults/6 | DONE | reversal in `plugin::plan_uninstall`; marketplace kept |
| plugin-defaults/7 | DONE | `plugin-installed` / `plugin-missing` / `plugin-unsupported`; gate green |

---

## Requirements Trace

| ID | Requirement | Units |
|---|---|---|
| R1 | defaults installed per host | 4, 5 |
| R2 | CLI and store overrides | 2, 5 |
| R3 | documented skip for hosts that cannot | 4, 7 |
| R4 | doctor names installed and missing | 7 |
| R5 | uninstall reverses exactly what was added | 3, 6 |
| R6 | idempotent repeat install; change plans removal | 3, 4 |
| R7 | planning is offline | 4 |

---

## Units

### plugin-defaults/1 — spec

Product, tech and this plan; the `plugin-defaults` row in `docs/spec/plan.md`.
**Verify:** `vibe-spec validate --strict` — 0 errors, 0 warnings.

### plugin-defaults/2 — `plugins.install`

`StoreConfig::plugin_install: Option<Vec<String>>` parsed from
`plugins.install` (array of non-empty strings; a wrong shape is the usual
`Err` naming the key). **Verify:** `cargo test -p vibe store::config` — a set, an
empty array and a wrong type.

### plugin-defaults/3 — state record

`owned.extra_plugins: BTreeMap<String, Vec<String>>` plus
`OwnedEdit::ExtraPlugins { host, plugins }`; written sorted, omitted when empty,
counted by `record_count`, and true for `host_records`. **Verify:**
`cargo test -p vibe state` — round-trip and removal.

### plugin-defaults/4 — the plan

`crates/vibe/tests/plugin_extras.rs` first, modelled on `adapter_plugin.rs`:
exact `Vec<String>` argv per host (R1), a store set and an empty store set (R2),
the skip note for OpenCode and Hermes (R3), idempotence and a narrowed set (R6).
Then `adapters/marketplace.rs` to make them pass. **Verify:**
`cargo test -p vibe --test plugin_extras`.

### plugin-defaults/5 — install wiring

`SetChoice` on `InstallOpts`, `--plugin` (repeatable) and `--no-plugins` on
`vibe install`, precedence resolved in one function, `plan_install` called for
every selected host in the install loop. **Verify:** `cargo test -p vibe --test
cmd_install` — the flag parse and the resulting plan.

### plugin-defaults/6 — uninstall

`plan_uninstall` called from `plugin::plan_uninstall` so every plugin host
reverses its extras when it reverses vibe's own plugin; no marketplace removal.
**Verify:** `cargo test -p vibe --test plugin_extras` (removal arm) and
`cargo test -p vibe --test cmd_uninstall`.

### plugin-defaults/7 — doctor and gate

`Inputs` carries the store; `checks.rs` reports `plugin-missing` /
`plugin-installed` per id and one `plugin-unsupported` note for OpenCode and
Hermes. **Verify:** `cargo test -p vibe --test doctor_plugins`, then
`vibe-spec validate --strict`, `cargo test -p vibe`, `bash tests/skills/run.sh`.
