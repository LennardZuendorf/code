---
type: feature-tech
feature: tooling-manifest
sibling: product.md
parent: ../../tech.md
updated: 2026-12-07
---

# Feature: Tooling Manifest — Architecture

One Rust module owns the declaration and the verdict; `install` and `doctor`
are renderers of the same `evaluate`. The only new CLI surface is three install
flags and, on a TTY, a prompt. The plugin argv, the payload trees and the
reversal path do not change.

**Parent:** [../../tech.md](../../tech.md)
**Requirements:** [product.md](product.md)
**Plan:** [plan.md](plan.md)

---

## The manifest (`crates/vibe/src/tooling.rs`)

A `const` table, not a JSON file: the binary already embeds its payload and a
checked-in JSON would need a parser and a second copy in tests. The table is
the single source.

```rust
pub enum Mechanism { Shipped, Marketplace, OnPath }

pub struct Item {
    pub id: &'static str,          // stable: `superpowers`, `vibe-spec`, `jq`
    pub what: &'static str,       // one line, for the report
    pub mechanism: Mechanism,
    pub hosts: &'static [Harness],// every harness that needs it
    pub required: bool,
    pub hint: &'static str,       // OnPath: the platform install command
}

pub const ITEMS: &[Item] = &[ /* vibe-spec, vibe-flow, superpowers, feature-dev,
                                 bash, jq, git */ ];
```

| id | mechanism | hosts | required | why |
|---|---|---|---|---|
| `vibe-spec` | shipped | all | yes | the spec skill and the hooks run it |
| `vibe-flow` | shipped | all | yes | the flow skill and the hooks run it |
| `superpowers` | marketplace | claude, codex, droid, omp | yes | the flow delegates its states to it |
| `feature-dev` | marketplace | claude | yes | the Claude flow's design/review path |
| `bash` | on-path | all | no | the shipped skills' legacy scripts; the Rust binaries are the primary path |
| `jq` | on-path | all | no | the bash hook fallback and the legacy scripts; `vibe flow` does not need it |
| `git` | on-path | all | no | task workspaces and `vibe-spec promote`; a base install does not |

`required` means "the shipped skills fail without it", and `OnPath` items are
`required: false` because vibe cannot install its host's package manager — the
report names the fix instead. The skills suite asserts that every tool named in
a `compatibility:` line is an item id, so the table cannot silently lose `jq`.

## The verdict

```rust
pub enum Status { Installed, Present, Missing, NotNeeded, Skipped }

pub struct ToolRow {
    pub id: &'static str,
    pub mechanism: Mechanism,
    pub required: bool,
    /// Selected harnesses that need it; empty for an OnPath item.
    pub hosts: Vec<Harness>,
    pub status: Status,
    pub detail: String,
}

pub fn evaluate(
    paths: &Paths,
    state: &State,
    store: &Store,
    selected: &[Harness],
    path_var: Option<&str>,
    exe: &Path,                      // where the multicall links live
    choice: Option<&SetChoice>,      // install's CLI override; None in doctor
    installed: &BTreeSet<&'static str>, // items this run's plan changed
) -> Vec<ToolRow>;
```

- **needed**: `hosts = selected ∩ item.hosts` (an empty `item.hosts` means
  every harness). Empty intersection → `NotNeeded`, detail naming the absent
  harness (`claude not detected`).
- **Marketplace**: wanted per host from `choice` else `store.plugins.install`
  else the host default (`adapters::marketplace::resolve`). A host whose wanted
  set omits the id makes the item `NotNeeded` for that host; the item is
  `Present` only when every needed host records `id@claude-plugins-official` in
  `state.owned.extra_plugins`. `Installed` when this run added the record
  (doctor, with no run context, reads the same record as `Present`).
- **Shipped**: `Installed` when this run created the link (its state record is
  new); `Present` when the link beside `exe` resolves to `exe`; `Skipped` when a
  file or link vibe did not create holds the name (it is kept, never replaced)
  or when the binary is a cargo build-directory binary (install writes no links
  there); `Missing` otherwise.
- **OnPath**: `doctor::find_on_path`. `Present` or `Missing` with `hint`.

`install` computes the rows after `exec::apply` (so `Installed` reflects what
landed) and puts them in `Outcome.tooling`; the renderer prints them as
`tooling <id> <status> (detail)` in text mode and as a `tooling` array in JSON.
A required row that is `Missing` is pushed to `outcome.failed`, which makes the
run exit 1. `doctor` builds the same rows (with `installed` empty) and renders
the table plus findings: `tool-missing` is a `Failure` when the item is
required, a `Note` otherwise.

## Install selection and the dialogue

`InstallOpts` grows `only: Option<Vec<&'static str>>` and `yes: bool`.
`main.rs` resolves:

- `--scope=repo|user|global`: `repo` → `Local(git root)`, `user` and `global`
  → `Global` (the two are the same store; the prompt and docs say so),
  conflicting with `--global` / `--local` / `--claude-cloud`.
- `--only=A,B`: validated against `ITEMS` (unknown id is a usage error). It
  filters the multicall links and each host's marketplace set; vibe's own
  plugin, skills and hook wiring is not a manifest item and is always installed.
- `--yes`: no prompt. The dialogue runs only when stdin is a terminal (or
  `VIBE_INTERACTIVE=1` for the test harness), no host flag was given, and
  `--yes` / `--claude-cloud` are absent.

The dialogue prints the detected harnesses numbered, accepts `Enter` (all
detected) or a list of numbers/ids, then — inside a git work tree — asks where
and preselects `this machine`. `Enter`/`Enter` therefore reproduces `--yes`
exactly: same harness set (`explicit: false`), same `Scope::Global`. Choosing
`this repo` sets `Scope::Local(root)` and the run also writes the repository
init, as `vibe install --local` does.

## Boundaries

- `adapters/marketplace.rs` is untouched: the manifest calls its `resolve` and
  reads the state record it writes. `--only` narrows the `SetChoice` passed in.
- `install.sh` still installs the binary and its three links; the manifest's
  `Shipped` items are the same links, so install and the bootstrapper agree.
- `vibe#196` (moving `.vibe/last-inject`, `.vibe/spec-session` and
  `.vibe/install-state.json` under `.vibe/run/`) is a layout migration with its
  own issue and guard PR; this feature reports the repository scope it finds
  and does not change the ignore lines.
