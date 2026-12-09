# Tooling and skill reliability implementation plan

**Execution method** · Subagent-driven implementation. Use `superpowers:subagent-driven-development` after plan approval. Execute one independently verifiable unit at a time.

**Goal** · Let users select detected agents and confirm destination and scope before installing. Make partial installs, diagnostics and the six shipped skills agree with the resulting installation.

**Architecture** · Reuse the Rust CLI’s host detector, dialogue, installation planner, marketplace adapters and doctor. Separate the public skill directory from the key used to locate runtime flow data.

**Tech stack** · Rust workspace, existing host CLIs, Markdown, Bash and the existing parity fixtures.

**Spec:** [Approved design](../specs/2026-12-08-tooling-skill-reliability-design.md)

## Global constraints

- Work in a checkout dedicated to implementation. Take the baseline from that checkout and cite the unit ID in each regression test. Keep frozen oracles intact.
- Use isolated homes and explicit CLI fixtures. Inspect writes and host calls as well as stdout and exit codes. Use Rust 1.88 and existing dependencies.
- Keep host-specific install and uninstall ownership, cloud automation and user-approved trust intact. Confirm before deleting files. Commits, pushes and releases require a separate request.
- Repository paths below are relative to its root. The design and plan belong in the repository’s Superpowers specs and plans directories once the host can register their skill invocations. In the repository, use the relative spec link `../specs/2026-12-08-tooling-skill-reliability-design.md`.

## Review focus

| Risk | Where it is tested |
|---|---|
| A closed terminal accepts defaults or creates state | Unit 1 |
| A partial install forgets a plugin, including on retry | Unit 2 |
| Doctor calls a plugin healthy using stale ownership data | Unit 3 |
| A legacy skill directory shadows flow data or loses a live cursor | Unit 5 |
| Fixing OMP duplicates removes the only skills in a standalone release | Unit 6 |

### 1. Select agents and confirm before writes · tooling-skill-reliability/1

**Files** · `crates/vibe/src/main.rs`, `crates/vibe/src/cmd/install.rs`, `crates/vibe/tests/cmd_tooling.rs`, `crates/vibe/tests/cmd_install.rs`. Extend existing `Answers`, `ask`, `install_command` and host-selection tests.

- [ ] Add failing interactive fixture cases in a Git root, a nested directory and a directory outside Git. Cover zero, one and several eligible hosts and a detected config-only host. Assert eligibility uses each adapter’s existing CLI requirements. Explicitly exercise a host that can be wired from configuration alone.
- [ ] Show selected marks, stable numbers, names and disabled reasons. Enter accepts all enabled rows. A comma-separated subset replaces the selection. Invalid or disabled choices must never broaden it. With zero eligible hosts, print a diagnostic and return before starting installation.
- [ ] Resolve explicit host and scope choices once. An explicit host list suppresses only host selection. An explicit scope suppresses only scope selection. In Git show the actual repo destination, including for `--local DIR`. Present user scope outside Git. If local mode also needs a user-level marketplace, store or host setting, include it in the summary.
- [ ] End interactive installation with `Install now? [y/N]`. Accept explicit y/yes. Enter, no, EOF or interruption before approval leaves the file tree and mutating host-call log untouched. Include the store, lock, plugin payload and links in the assertion. Run read-only discovery and preview first. Apply only after approval. Keep dry-run, non-TTY scripts, `--yes` and `--claude-cloud` covered separately.
- [ ] Report per-host updated, already configured, skipped or failed results from the applied actions. Test a repeat install and a mixed-success run. Preserve existing machine-readable outputs where applicable. Run `cargo test --locked -p vibe --test cmd_tooling --test cmd_install --test cmd_install_local` and the installer module unit tests.

### 2. Preserve unselected tooling · tooling-skill-reliability/2

**Files** · `crates/vibe/src/cmd/install.rs`, `crates/vibe/src/adapters/marketplace.rs`, `crates/vibe/tests/cmd_tooling.rs`, `crates/vibe/tests/plugin_extras.rs`.

- [ ] Start with both default Claude extras owned. Run `--only=superpowers`, then `--only=jq`. Assert zero uninstall calls, both records retained and no unselected plugin changes in either plan. Include one previously missing selected item.
- [ ] Assert fresh `--only=jq` still performs core host wiring and requested repository initialization. The filter applies to manifest items, per the tooling-manifest contract.
- [ ] Pass the tool filter to reconciliation so it bounds both planned actions and edits to ownership. Keep full desired-set semantics for an unfiltered install. Exercise full `--no-plugins` and a partial failure followed by retry.
- [ ] Run `cargo test --locked -p vibe --test plugin_extras --test cmd_tooling --test cmd_uninstall`. Inspect the fixture call log and persisted records on both runs.

### 3. Reconcile live plugin status with ownership · tooling-skill-reliability/3

**Files** · `crates/vibe/src/cmd/doctor.rs`, `crates/vibe/src/cmd/doctor/checks.rs`, `crates/vibe/src/tooling.rs`, `crates/vibe/src/adapters/marketplace.rs`, `crates/vibe/src/cmd/install.rs`. Tests in `cmd_doctor.rs`, `cmd_tooling.rs` and the existing host CLI doubles under `crates/vibe/tests/common/`.

- [ ] Test these outcomes with exact plugin IDs: listed and owned, listed and unowned, absent and owned, absent and unowned, and listing unavailable. Include a lookalike ID and a host whose CLI offers no listing. A failed query cannot establish absence.
- [ ] Reuse the host-aware listing parser and capture one observation per host per check. Feed observations to both the detailed doctor findings and the tooling verdict. Preserve the existing host trust advice. A confirmed missing required dependency on any selected host takes precedence over success on another. An unavailable listing identifies what could be verified from records.
- [ ] Repair confirmed missing desired extras through the existing installer. Preserve user ownership of pre-existing plugins. Record a repair after successful apply and report partial failures. A retry when the plugin is now present must make zero mutating marketplace calls.
- [ ] If a supported listing fails transiently, report the query failure and leave plugin ownership and actions for that host pending for retry. If the adapter has no listing capability by design, retain its existing initial install and recorded-rerun behavior and label the evidence as record-based.
- [ ] Run `cargo test --locked -p vibe --test cmd_doctor --test cmd_tooling --test plugin_extras --test cmd_install`. Assert doctor exit status, JSON tooling rows, human-readable findings and mutating host calls.

### 4. Align release instructions and build detection · tooling-skill-reliability/4

**Files** · `README.md`, `install.sh` (behavior reference), `crates/vibe/build.rs`, `crates/vibe/src/main.rs`, `crates/vibe/src/cmd/common.rs`, `crates/vibe/tests/readme_recipe.rs`, `crates/vibe/tests/cmd_tooling.rs`.

- [ ] Exercise the documented release command against the released CLI and the checkout recipe against the candidate. Keep the release recipe usable on 0.5.0. Describe `--from-source` as the bootstrapper’s fallback. Use an explicit checkout build for users who want current main.
- [ ] Expose the source revision when known through a diagnostic or verbose version path. Keep the package version and release asset naming stable. Verify a Git checkout and a source archive without Git metadata.
- [ ] Reproduce the false installed-binary classification with a custom target whose path contains no component named `target`. Verify with the standard target, a custom target, and a packaged/copied binary. Use build-profile information and the actual executable location. Keep a relocated installed binary usable and protect occupied foreign links.
- [ ] Run `cargo test --locked -p vibe --test readme_recipe --test cmd_tooling` in the standard layout and with `CARGO_TARGET_DIR` set to a fresh custom directory. Both runs must pass.

### 5. Align skill directories and preserve old installations · tooling-skill-reliability/5

**Files** · `crates/vibe/build.rs`, `crates/vibe/src/payload.rs`, `crates/vibe/src/cmd/install.rs`, `crates/vibe/src/repoinit.rs`, `crates/vibe-flow/src/paths.rs`, `crates/vibe-flow/src/orders.rs`, repository skill links and their fixtures. Inspect `crates/vibe/src/workspace/bootstrap.rs` for task-workspace lookup.

- [ ] Exercise fresh packaged installs and upgrades from the six-directory legacy toolkit. Assert each published directory equals its frontmatter name. Verify any still-supported legacy `vibe-root` entry resolves to the router without publishing a seventh skill. The task source directory can remain `tasks/` because it ships as `task/`.
- [ ] Map public names at packaging/projection time. Keep `.agents/flow` and the embedded data as the canonical flow sources. Distinguish a router-only `skills/vibe` from a legacy directory containing a flow machine. Resolve the legacy machine's built-in `vibe` order key to flow data and preserve custom sibling skill resolution.
- [ ] Handle old/new/mixed layouts, missing or invalid preferred data, a live legacy cursor and receipts, occupied user directories, repeated installation, and uninstall. Update repo-local links, documented paths and test helpers together. Preserve user-owned copies and runtime bytes.
- [ ] Run `cargo test --locked -p vibe-flow` and `cargo test --locked -p vibe --test payload --test config_worktrees --test cmd_install_local --test cmd_local_flow --test task_bootstrap`. Assert `flow orders` still returns the state-specific instructions on fresh and upgraded fixtures.

### 6. Give OMP one copy of each bundled skill · tooling-skill-reliability/6

**Files** · `crates/vibe/src/payload.rs`, `crates/vibe/src/adapters/omp.rs`, `crates/vibe/src/adapters/skills.rs`, `crates/vibe/src/cmd/doctor/checks.rs`. Tests in `adapter_omp.rs`, `payload.rs`, `cmd_doctor.rs`, and `e2e.rs`.

- [ ] Test an OMP-only standalone install with no checkout or external toolkit, OMP with a shared hub, and OMP alongside another hub consumer. Compare the effective registered skill IDs and origins. Keep unrelated user skills visible.
- [ ] Choose one shipped source per OMP skill in each layout. Keep the plugin copy when it is the only source. Use source identity and ownership to reconcile overlap, accounting for shared consumers and previous installations. If duplicate user-owned entries cannot be changed safely, identify both actual origins in doctor.
- [ ] Run `cargo test --locked -p vibe --test adapter_omp --test payload --test cmd_doctor`. Run the repository’s isolated live OMP discovery check when its CLI is available. Verify six unique bundled skills and successful discovery of a custom hub skill.

### 7. Correct the six skill contracts and validate the package · tooling-skill-reliability/7

**Files** · `{vibe,flow,spec,review,tasks,config}/SKILL.md`, `tests/skills/cases/{setup,spec-skill,tooling-manifest,docs}.sh`, existing selection fixtures and payload tests.

- [ ] Put the distinguishing intent first in each description. Test ordinary and near-miss prompts, including the small fixes covered by the existing selection suite. Add config to the root argument hint, routing table and injected route. Distinguish store setup from workflow setup.
- [ ] Derive or check flow transition prose against the machine, including the legal next states after `strategy.spec`. In spec, distinguish an absent root from a bad configured path or malformed config using diagnostics as well as exit codes. Include the typed notes strategy may edit.
- [ ] Correct review wording to require independent confirmation for a blocking finding and show optional S-1 `human_checks` in the reviewer contract. Clarify the single-repository workspace case and what removal does to dirty and ignored files. Lead config with status, preview and local refresh. Document which store changes the CLI manages.
- [ ] Enumerate all six packaged skills from the shipping inventory. Validate frontmatter, public names, bundled links and declared tool requirements; compare required versus optional tools with the manifest. A test must fail when a new shipped skill is absent from the coverage. Keep the engine’s extracted review fences and injected orders covered.
- [ ] Run `cargo build --locked -p vibe-spec`, `bash tests/skills/run.sh`, `cargo test --locked -p vibe-flow --test review_brief` and `cargo test --locked -p vibe --test payload`. Inspect the short card text for all six entries in an isolated candidate installation.

## End-to-end verification and handoff

- [ ] In a disposable home, capture the terminal interaction for select-all, subset, single detected agent, decline, EOF and zero eligible. Compare filesystem snapshots and mutating host calls before and after the confirmation boundary. Compare a confirmed default run with `--yes`.
- [ ] Apply a scoped partial upgrade to a legacy fixture, run doctor, rerun install, remove the owned components and verify the user's files and other hosts’ skills remain available.
- [ ] Run `bash tests/run.sh` and `vibe-spec validate --strict`. Record real outputs and any skipped live hosts in the verification receipt. Present the result at the verify-to-ship gate.
