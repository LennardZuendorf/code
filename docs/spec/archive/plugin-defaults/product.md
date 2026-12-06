---
type: feature-product
feature: plugin-defaults
sibling: tech.md
parent: ../../product.md
updated: 2026-12-03
---

# Feature: Plugin Defaults — Product

A `vibe install` today wires vibe's own plugin and nothing else, while the flow
it installs delegates to `superpowers:brainstorming`, `superpowers:writing-plans`,
`superpowers:test-driven-development` and `superpowers:systematic-debugging`.
On a machine where nobody added those by hand — a Claude cloud container, a fresh
CI image — every delegation is a silent no-op. `vibe install` therefore installs
the workflow's declared dependencies from the official
`claude-plugins-official` marketplace: `superpowers` for every host that can take
a marketplace plugin, plus `feature-dev` for Claude. A human who wants a different
set says so on the command line or in `store.json`, and `vibe doctor` and
`vibe uninstall` tell the truth about what was installed.

**Parent:** [../../product.md](../../product.md)
**Architecture:** [tech.md](tech.md)
**Plan:** [plan.md](plan.md)

---

## Scope

| | |
|---|---|
| **Owns** | `crates/vibe/src/store/config.rs`, `crates/vibe/src/adapters/marketplace.rs` (new), `crates/vibe/src/adapters/mod.rs`, `crates/vibe/src/adapters/plugin.rs`, `crates/vibe/src/plan.rs`, `crates/vibe/src/state.rs`, `crates/vibe/src/cmd/install.rs`, `crates/vibe/src/cmd/uninstall.rs`, `crates/vibe/src/cmd/doctor.rs`, `crates/vibe/src/cmd/doctor/checks.rs`, `crates/vibe/src/main.rs` (install flags only), `crates/vibe/tests/plugin_extras.rs` (new), `crates/vibe/tests/doctor_plugins.rs` (new), `docs/spec/features/plugin-defaults/**`, the `plugin-defaults` row in `docs/spec/plan.md` |
| **Does not own** | vibe's own plugin payload and marketplace (`crates/vibe/src/payload.rs`, `adapters/plugin.rs` install path beyond the shared record shape); the OpenCode shim; the flow state machine and its `superpowers:` delegations; the official marketplace catalogue (read-only input); anything under `oracles/` |

---

## Requirements

### Requirement: `vibe install` MUST install the flow's declared plugins (R1)

For every selected host whose CLI supports marketplace plugins, `vibe install`
registers the `claude-plugins-official` marketplace and installs the host's
default set at user scope, before or after vibe's own plugin, as extra
`plugin` calls. Claude's default set is `feature-dev` and `superpowers`; Codex,
Droid and OMP get `superpowers`. The defaults are plan items only: nothing runs
during planning, and no test touches the network.

#### Scenario: a fresh Claude install plans both plugins

- **Given** an empty state and a home with no plugin records
- **When** `vibe install --claude --dry-run` plans
- **Then** the plan holds `claude marketplace add anthropics/claude-plugins-official --scope user`
- **And** `claude install feature-dev@claude-plugins-official -s user -y`
- **And** `claude install superpowers@claude-plugins-official -s user -y`

#### Scenario: Codex gets superpowers and not feature-dev

- **Given** the same empty state
- **When** the Codex plan is built
- **Then** it holds `codex plugin marketplace add https://github.com/anthropics/claude-plugins-official.git`
- **And** `codex plugin add superpowers@claude-plugins-official`
- **And** no call names `feature-dev`

### Requirement: a CLI flag and a store field SHALL override the set (R2)

`--plugin <ID>` (repeatable) names exactly the plugins to install; `--no-plugins`
installs none. In `store.json`, `plugins.install` is an array of plugin ids and
an empty array means none. The CLI wins over the store, the store wins over the
per-host default, and a host that is not named is untouched.

#### Scenario: the store narrows Claude to superpowers

- **Given** `store.json` with `"plugins": {"install": ["superpowers"]}`
- **When** the Claude plan is built
- **Then** only the marketplace add and `superpowers` are planned

#### Scenario: the CLI empties the set

- **Given** a store that lists both plugins
- **When** `vibe install --claude --no-plugins` plans
- **Then** no `plugin install` call is planned

### Requirement: a host that cannot install plugins SHALL be told so (R3)

OpenCode has no marketplace plugin CLI (`opencode plugin add` takes an npm or git
JS plugin) and Hermes validates `plugin.yaml` or a portable `plugin.json`, which
`obra/superpowers` does not ship. Those hosts plan nothing and say why; doctor
repeats the gap as a note, so the omission is never silent.

#### Scenario: OpenCode install is not silent

- **Given** an OpenCode install
- **When** the plan is built
- **Then** no plugin call is planned
- **And** a note names `superpowers` and the reason OpenCode cannot take it

### Requirement: doctor MUST report each expected plugin per host (R4)

For every examined host that supports marketplace plugins, `vibe doctor` names
each expected plugin and whether the host's own `plugin list` shows it. A missing
plugin is a warning with the `vibe install --<host>` fix; an installed one is a
note. Hosts that cannot install get one note naming the gap.

#### Scenario: the cloud container reports superpowers missing

- **Given** a state whose extras record is absent and a `claude plugin list` that shows no plugins
- **When** `vibe doctor --claude` runs
- **Then** a `plugin-missing` warning names `superpowers@claude-plugins-official`
- **And** the message says to run `vibe install --claude`

### Requirement: uninstall SHALL reverse exactly what install added (R5)

`vibe uninstall` uninstalls the recorded extra plugins for the selected hosts and
drops the record. It never removes the `claude-plugins-official` marketplace:
that marketplace may predate vibe and other plugins depend on it.

#### Scenario: uninstall leaves the marketplace alone

- **Given** a recorded extras set of `feature-dev` and `superpowers` for Claude
- **When** the Claude uninstall plan is built
- **Then** it uninstalls both plugins at user scope
- **And** it holds no `marketplace remove` call

### Requirement: a second install SHALL plan nothing (R6)

The recorded set is the desired set, so a repeat install plans no calls. When the
set changes, the dropped ids are uninstalled and the added ones installed, in that
order.

#### Scenario: narrowing the set removes feature-dev

- **Given** a record of `feature-dev` and `superpowers` for Claude
- **When** the plan is built for `["superpowers"]`
- **Then** it plans `claude uninstall feature-dev@claude-plugins-official -s user` and nothing else
