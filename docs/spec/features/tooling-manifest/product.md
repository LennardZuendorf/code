---
type: feature-product
feature: tooling-manifest
sibling: tech.md
parent: ../../product.md
updated: 2026-12-07
---

# Feature: Tooling Manifest — Product

`vibe install` ships instructions whose dependencies it never installs. In a
Claude Code on the web container the first real v0.5 session ended with the
skills and the plugin in place and the agent reporting missing tools, because
nothing in the install path declared what the skills assume and nothing
reported what was absent. A half-install looked green.

This feature gives the installer one declared dependency surface, installs the
part of it vibe can install, reports every item it cannot install, and makes
`vibe doctor` read the same declaration so the two cannot disagree.

**Parent:** [../../product.md](../../product.md)
**Architecture:** [tech.md](tech.md)
**Plan:** [plan.md](plan.md)

---

## Scope

| | |
|---|---|
| **Owns** | `crates/vibe/src/tooling.rs` (new), `crates/vibe/src/cmd/install.rs`, `crates/vibe/src/cmd/doctor.rs`, `crates/vibe/src/cmd/common.rs` (tooling block), `crates/vibe/src/exec.rs` (`Outcome.tooling`), `crates/vibe/src/main.rs` (`--yes`, `--scope`, `--only`, the TTY dialogue), `crates/vibe/src/lib.rs`; `crates/vibe/tests/cmd_tooling.rs`, `crates/vibe/tests/common/mod.rs` (stdin), `tests/skills/cases/tooling-manifest.sh`; `docs/spec/features/tooling-manifest/**`, the `tooling-manifest` row in `docs/spec/plan.md`, `docs/spec/areas/installer.md` |
| **Does not own** | The plugin-defaults machinery (`adapters/marketplace.rs` keeps its argv and reversal), `AGENTS.md` / `SOUL.md` (guarded), `install.sh`, the payload trees, `vibe#196` (the `.vibe/run/` layout move) and `vibe#198` (the committed-config guard), any change to a security invariant; `README.md` stays owned by `skill-revision` until #103 closes — this feature edits its install section only |

---

## Requirements

### Requirement: One declared dependency surface (R1)

The binary MUST declare every piece of tooling vibe expects in one table: an id,
what it is, how it is obtained (shipped link, official-marketplace plugin, or
already on `PATH`), the harnesses that need it, and whether it is required.
`vibe install`, `vibe doctor` and the skills suite MUST read that one
declaration, and MUST NOT keep a second copy of the ids.

#### Scenario: a skill declares a new tool

- **Given** a root skill's `compatibility:` line names a tool
- **When** `bash tests/skills/run.sh` runs
- **Then** the tooling-manifest case passes only if the manifest declares that id

#### Scenario: the ids are copied

- **Given** an id declared in `crates/vibe/src/tooling.rs`
- **When** the skills suite counts declarations of that id under `crates/vibe/src`
- **Then** exactly one file declares it

### Requirement: Install covers the detected harnesses' union (R2)

`vibe install` MUST install the tooling that the selected harnesses need, unioned
and deduplicated. It MUST NOT install another harness's tooling. Every item MUST
end with one report line: `installed`, `present`, `missing` or `not-needed`, with
the reason for the last two and the fix for `missing`.

#### Scenario: only Claude is installed

- **Given** a home where only `claude` has a CLI and a configuration directory
- **When** `vibe install --yes` runs
- **Then** the report has one line per manifest item
- **And** `superpowers` and `feature-dev` are `installed`
- **And** the fake `claude` was asked to install both

#### Scenario: a harness is absent

- **Given** Codex and OpenCode are detected and Claude is not
- **When** `vibe install --yes` runs
- **Then** `feature-dev` is `not-needed` with the reason `claude not detected`
- **And** no host runs a `feature-dev` install

### Requirement: Doctor reads the same verdict (R3)

`vibe doctor` MUST list every manifest item as present, missing, not-needed or
skipped, with the same status `vibe install` reported on the same machine, and
`--json` MUST carry the same rows as a `tooling` array. A required item that is
needed and missing MUST be a failure finding; an optional one MUST be a note.

#### Scenario: install and doctor on the same home

- **Given** a successful install in a home with only Claude
- **When** the install report is compared with `vibe doctor --json`
- **Then** every item's status matches, after `installed` is read as `present`

### Requirement: Install never reports a green half-install (R4)

The run MUST exit non-zero when a required item is needed and still absent after
apply, and MUST name the item and its fix. An optional item that is missing MUST
be reported, not failed. A name that some other file already occupies MUST be
reported as `skipped` and kept, never replaced.

#### Scenario: a required link cannot be placed

- **Given** a build binary and no `vibe-spec` link, or a foreign file in its place
- **When** `vibe install` runs
- **Then** the run reports `missing` (failure) or `skipped` (kept) accordingly
- **And** never claims the item is installed

### Requirement: The dialogue asks what and where; flags answer the same (R5)

On a TTY, `vibe install` MUST ask which of the detected harnesses to wire (all
preselected) and, inside a git work tree, where to write: this machine's store
(default) or this repository. `--yes` MUST accept exactly the dialogue defaults;
`--scope=repo|user|global` MUST name the place; `--only=<item>` MUST narrow the
manifest items. `vibe install --claude-cloud` MUST stay non-interactive and
user-scope.

The prompt MUST NOT write outside the chosen scope, and `user` and `global` MUST
name the same single store, because this build has no third configuration layer.

#### Scenario: the two non-interactive answers

- **Given** two identically built homes
- **When** one runs `vibe install --yes` and the other answers `Enter` at both prompts
- **Then** the trees and the report lines are identical

#### Scenario: the cloud entry point

- **Given** `vibe install --claude-cloud`
- **When** stdin is a terminal
- **Then** no prompt appears and only Claude is wired at user scope

### Requirement: The README leads with the shortest path (R6)

The README's install section MUST lead with "ask Claude to install vibe", MUST
keep `install.sh` documented as the automatic-every-session path, and MUST keep
`vibe install --claude-cloud` as the cloud entry point. The manifest and the
per-item report MUST be documented where a reader looks for install behaviour.

#### Scenario: the cloud recipe stays intact

- **Given** the README's "Claude Code on the web" section
- **When** `cargo test -p vibe --test readme_recipe` runs
- **Then** the recipe still fetches `install.sh`, runs it and calls `--claude-cloud`

---

## Non-goals

- Installing another project's tooling for it; the manifest is vibe's own
  dependency surface.
- A package manager. `OnPath` items are reported with the platform's install
  command; vibe does not run it.
- A third configuration layer for the word "global"; see R5.
