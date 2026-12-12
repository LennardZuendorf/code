<!-- vibe-spec: literal-file -->
# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- **The release notifies the Homebrew tap instead of pushing to it.** The publish job sends one
  `repository_dispatch` after the release is public; the tap's reconciler renders
  `Formula/vibe-kit.rb` with `packaging/homebrew/render` at the tag and auto-merges. A missing
  `HOMEBREW_TAP_TOKEN` or a failed dispatch fails the step. `brew-install.yml` is now
  `workflow_dispatch` only, since a release trigger raced the tap.

## [0.6.1] - 2026-12-10 — install and skill discovery, made reliable (vibe#192–#215)

The 0.6.0 content, with the release gate fixed. `v0.6.0` was tagged and **published
nothing**: its packaging step rejected the version string `--version` has emitted since
#210, so two of the four build legs failed before any asset existed. The version is
0.6.1 because 0.6.0's tag was deleted rather than moved.

### Added

- **Every release now proves `brew install`.** `brew-install.yml` fires on `release: published`
  for stable tags and runs `scripts/check-brew-install.sh`: tap the shared tap from cold on
  ubuntu and macos, wait for it to carry the tag's version, install `<tap>/vibe-kit`, assert
  `vibe --version` is the tag-derived version and that `vibe-spec`/`vibe-flow`/`vibekit` are
  symlinks to it, `brew test`, then uninstall and assert no alias survives. The Homebrew path
  was the first install line in the README and no machine had ever run it: a sibling cask that
  broke the tap *load* on Linux (homebrew-tap#5) could not have been reported by any gate here.

- **`vibe install` shows you what it will do, then asks.** It detects supported agents,
  preselects the eligible ones, and shows the scope and every destination before writing.
  Unattended runs and explicit host selections still work without a prompt. (#210)
- **`vibe install` installs the tooling its skills assume.** One manifest declares the
  shipped `vibe-spec`/`vibe-flow` links, the `superpowers` and `feature-dev` marketplace
  plugins, and `bash`/`jq`/`git` on `PATH`; install writes the union for the **detected**
  harnesses and reports every item, and `doctor` reads the same manifest, so the two
  cannot disagree. Closes #195. (#199)
- **Releases publish themselves.** The release workflow renders the Homebrew formula from
  the assets it just built and opens the tap PR, refusing to move the tap backwards. (#208)
- **Every release now proves it installs.** `clean-install.yml` fires on
  `release: published`, running the published tarball through `install.sh`, `doctor`,
  re-install and uninstall on both `ubuntu-latest` and `macos-latest`. Before this it had
  run zero times in its existence. (#200)

### Changed

- **Missing, user-owned and Vibe-owned plugins are three different things now.** Install
  and doctor read native plugin listings instead of inferring, and a filtered install
  preserves every tool you did not select. (#210)
- **Host lifecycle follows each host's own rules.** Droid reuses an existing official
  marketplace registration after checking its source; OMP records when Vibe created the
  registration and uninstalls through OMP's own command after checking its dependencies. (#210)
- **The six packaged skill directories match their public names**, and OMP discovers one
  copy of each. Existing installs keep their cursor and evidence. (#210)
- **Runtime state moved under `.vibe/run/`**, so the repo ignore is one line instead of
  four files that each went stale as the runtime grew. Existing installs migrate, and a
  `.vibe/install-state.json` from the old layout still uninstalls. (#203)
- `vibe review`'s "engine missing" message names the real remedy — install from a vibe
  release — instead of pointing at `PATH`, where `npm i -g vibe-flow` is a stranger's
  package. (#205)

### Fixed

- **The hook failed open on every real guard block when the Rust `vibe-flow` was on
  `PATH`.** `flow/bin/hook.sh` proves a block by its exact bytes, and its guard proof was
  pinned to the engine's hint line while the port deliberately prints its own — so the shim
  rejected a block it had just printed and exited 0. The guard *decided* correctly and the
  proof allowed the write: the worst shape a gate can take. Both exact hints are accepted
  now. (#209)
- **`vibe review` refuses a foreign `vibe-flow` without executing it.** Identity comes from
  the file — same device and inode as the running executable, or a byte-identical copy —
  with a two-second bounded probe reserved for a sibling in the install directory, because
  the obvious remedy for our own error message was an npm package belonging to someone
  else. (#204, #207)
- **The release gate accepts the version suffix.** `release.yml`, `clean-install.yml` and
  the formula's `test` all matched `vibe X.Y.Z` exactly, so the revision suffix added in
  #210 failed packaging on every Linux leg. (#214)
- **The install recipe's three version copies are pinned to each other**, so a release that
  moves the tag but not the `--version` — or the sentence above it — fails a test instead of
  shipping a command that installs the wrong release. (#213)
- **Two `serde_json` advisories** (`RUSTSEC-2026-0649`, `-0650`) made `cargo deny` fail
  every PR; bumped to 1.0.157. (#202)
- **The repo ignore can no longer hide committed config.** `.vibe/spec.json` is tracked and
  written by `vibe install --local`; a pin asserts the runtime paths are ignored and the
  committed ones are not. (#198)

### CI

- Suites sharded into six parallel jobs; the monolith was 20.5 minutes and set the critical
  path. (#192)
- An acceptance check that silently did not run in CI now says `SKIP … did NOT run (NOT a
  pass)` instead of vanishing from the log. (#210)

## [0.6.0] - 2026-12-09 — install and skill discovery, made reliable (vibe#192–#211)

The release where the install path stops lying. Every change here makes something that
reported success stop reporting success when it isn't — including two gates that were
deciding correctly and exiting the wrong way.

### Added

- **`vibe install` shows you what it will do, then asks.** It detects supported agents,
  preselects the eligible ones, and shows the scope and every destination before writing.
  Unattended runs and explicit host selections still work without a prompt. (#210)
- **`vibe install` installs the tooling its skills assume.** One manifest declares the
  shipped `vibe-spec`/`vibe-flow` links, the `superpowers` and `feature-dev` marketplace
  plugins, and `bash`/`jq`/`git` on `PATH`; install writes the union for the **detected**
  harnesses and reports every item, and `doctor` reads the same manifest, so the two
  cannot disagree. Closes #195. (#199)
- **Releases publish themselves.** The release workflow renders the Homebrew formula from
  the assets it just built and opens the tap PR, refusing to move the tap backwards. (#208)
- **Every release now proves it installs.** `clean-install.yml` fires on
  `release: published`, running the published tarball through `install.sh`, `doctor`,
  re-install and uninstall on both `ubuntu-latest` and `macos-latest`. Before this it had
  run zero times in its existence. (#200)

### Changed

- **Missing, user-owned and Vibe-owned plugins are three different things now.** Install
  and doctor read native plugin listings instead of inferring, and a filtered install
  preserves every tool you did not select. (#210)
- **Host lifecycle follows each host's own rules.** Droid reuses an existing official
  marketplace registration after checking its source; OMP records when Vibe created the
  registration and uninstalls through OMP's own command after checking its dependencies. (#210)
- **The six packaged skill directories match their public names**, and OMP discovers one
  copy of each. Existing installs keep their cursor and evidence. (#210)
- **Runtime state moved under `.vibe/run/`**, so the repo ignore is one line instead of
  four files that each went stale as the runtime grew. Existing installs migrate, and a
  `.vibe/install-state.json` from the old layout still uninstalls. (#203)
- `vibe review`'s "engine missing" message names the real remedy — install from a vibe
  release — instead of pointing at `PATH`, where `npm i -g vibe-flow` is a stranger's
  package. (#205)

### Fixed

- **The hook failed open on every real guard block when the Rust `vibe-flow` was on
  `PATH`.** `flow/bin/hook.sh` proves a block by its exact bytes, and its guard proof was
  pinned to the engine's hint line while the port deliberately prints its own — so the shim
  rejected a block it had just printed and exited 0. The guard *decided* correctly and the
  proof allowed the write: the worst shape a gate can take. Both exact hints are accepted
  now, still one line, still no third. (#209)
- **`vibe review` refused a foreign `vibe-flow` and then stopped running candidates at
  all.** Identity comes from the file — same device and inode as the running executable, or
  a byte-identical copy — with a 2-second bounded probe reserved for a sibling in the
  install directory. A `PATH` candidate is refused **without being executed**, which
  matters because the obvious fix for our own error message was an npm package belonging to
  someone else. (#204, #207)
- **Two `serde_json` advisories** (`RUSTSEC-2026-0649`, `-0650`) made `cargo deny` fail
  every PR; bumped to 1.0.157. (#202)
- **The repo ignore can no longer hide committed config.** `.vibe/spec.json` is tracked and
  written by `vibe install --local`; a pin asserts the runtime paths are ignored and the
  committed ones are not. (#198)

### CI

- Suites sharded into six parallel jobs; the monolith was 20.5 minutes and set the critical
  path. (#192)
- An acceptance check that silently did not run in CI now says `SKIP … did NOT run (NOT a
  pass)` instead of vanishing from the log. (#210)

## [0.5.0] - 2026-12-06 — six capabilities, one config store (vibe#163–#191)

The release where the toolkit stops being four skills and a binary and becomes a
shape: a root skill that routes, five capability skills that do the work, and one
store the whole fleet projects from.

### Added

- **`vibe:config`, the sixth skill** — one store at `~/.config/vibe`, projected
  into every agent host by `vibe install` and `vibe config sync`. The rule it
  teaches: edit the store, then sync; never hand-edit a host file. (#188)
- **Activation eval** (`eval/activation/`) — measures which skills an agent
  actually loads, over 11 cases including two negative controls, by watching the
  agent read a `SKILL.md`. Prints per-case `PASS/FAIL`, and exits **2** when it
  cannot run and **1** when it cannot measure, so an unmeasured case can never
  read as a pass. (#189)
- **Claude Code on the web** — `vibe install --claude-cloud`, with a user-scope
  marketplace, checkout-parent block and per-event hook roots. (#176)
- **Repos without a spec root** are a recorded mode rather than a setup failure. (#173)
- **`superpowers` and `feature-dev`** install from the official marketplace,
  with CLI and `store.json` overrides. (#172)
- **Headless `vibe review`** with gate-bound evidence. (#178)
- **Plan gate** bound in the shipped flow instructions. (#171)

### Changed

- **Six skills, one router.** The root `vibe` skill routes; `spec`, `flow`,
  `review`, `task` and `config` do the work. `using-spec` is gone — routing is
  the root skill's job. (#185)
- **The spec is context; features conform** (D56). (#174)
- **The root skill reads cold** — no prior conversation needed. (#183)
- **Brand v8: "Vibe coding with structure."** Two renderings of the mark (solid
  tile, matrix); the lime volt tile is retired. "The vibe coding toolkit" is the
  category label, never the headline. (#177, #187)
- **README as a product page.** (#165)
- **Homebrew tap templates** carry the `vibe install` step. (#179)
- **CI: the rust legs are cached and `macos × 1.88` is retired.** It cost 23.7
  minutes — the slowest job in the workflow, 4× its ubuntu twin — to prove "1.88
  compiles on macOS", which no macOS user can hit. MSRV stays proven on ubuntu. (#191)

### Fixed

- **Three of five skill descriptions were invalid YAML.** `flow`, `review` and
  `tasks` carried raw quotes inside a quoted scalar: strict parsers dropped the
  skill, lenient ones truncated the description at the first inner quote, so the
  trigger lists were invisible on a real host. All six are block scalars now, and
  a guard fails the suite if any description is quoted. (#190)
- **The tap check could not fail** (#169), and the release now audits `vibe-kit`
  rather than `vibe`. (#163)
- **Each feature owns one path.** (#180)
- **Every fixture is reclaimed by its owner** — the scratch leaks that had been
  accumulating `vibe-*` directories across runs are closed in `vibe-flow`,
  `vibe-core`, `vibe-parity` and the CLI tests. (#160, #175, #181, #186)
- **Off the yanked `pin-project-lite` pin.** (#170)
- **Docs corrections:** the audit found claims that were false — a `cargo install`
  recipe that no longer recreates links, stale tracker rows, a Homebrew command
  that named the wrong formula. Corrected, with the crate READMEs written. (#182)

### Rebrand v8 — vibe coding with structure

#### Changed

- **Headline** is now "Vibe coding with structure." (was "Vibe coding, with a spine."). "The vibe coding
  toolkit." is the category label for About fields and registries, never the headline.
- **README, GitHub About and topics** use the v8 copy: five capabilities (spec, flow, review, task,
  config); `code-review` topic added; the agents hosts badge is dropped because agents are named, not counted.
- **Brand docs** describe two renderings of the mark (solid tile, matrix); the lime volt tile is retired.

## [0.4.0] - 2026-12-02 — one binary, one release, plugin install (vibe#38 #39 #110–#117)

### Added

- **One binary, one release train.** The workspace version is the release version. A `v<semver>` tag
  builds `vibe` for `{x86_64,aarch64}-apple-darwin` and `{x86_64,aarch64}-unknown-linux-musl` and
  publishes `vibe-<ver>-<triple>.tar.gz` plus `SHA256SUMS` on GitHub Releases. The three old tool
  plugins and three release trains are gone.
- **Two-command install.** `curl -fsSL …/install.sh | sh` fetches and verifies the release (the
  bootstrapper, about 120 lines of POSIX `sh`, replaces the 2230-line installer); `vibe install`
  wires the agents. `install.sh --version X.Y.Z`, `--bin-dir DIR` and `--from-source` are the only flags.
- **Homebrew tap package.** `packaging/homebrew/Formula/vibe-kit.rb.in` is the only template.
  `scripts/release/homebrew.sh <dist> <tap-checkout>` verifies `SHA256SUMS`, refuses a prerelease
  unless explicitly allowed, and writes `Formula/vibe-kit.rb` and nothing else into
  `LennardZuendorf/homebrew-tap`, a tap shared with `shards-cli`. The release publishes the tap
  after each stable release, and refuses to move it backwards.
- **`vibe install [hosts] [--global|--local]`** for claude, codex, droid, opencode, hermes and omp.
  Host flags are `--claude --codex --droid --opencode --hermes --omp` (and `--all`, which skips a host without its CLI instead of failing); `--harness` is superseded by the host flags (hidden alias kept).
  Claude, Codex and Droid install the embedded plugin through the agent's own plugin CLI and the
  plugin carries the hooks; OpenCode and OMP get a `vibe.ts` shim that calls `vibe hook`; Hermes is
  config-only. `--local` writes the agent's normal project config, merges the `AGENTS.md` block and
  seeds the flow cursor, and records its actions in `.vibe/install-state.json`.
- **`vibe uninstall`** reverses only recorded actions (and asserts the record list is non-empty before
  claiming a clean restore); **`vibe doctor`** checks plugin, hooks, binary path and major.minor
  version, and names host gaps (OpenCode Stop, Hermes Stop) as findings instead of failures.
- **Hooks run in Rust.** The `UserPromptSubmit` inject and `SessionStart` doctrine ports join the guard
  and Stop gate in `vibe hook`; hook commands are `"<abs vibe path>" hook <event> --host <id>`.
  No Node, no Python and no repo checkout at runtime. Hooks fail open except a proven guard block.
- `vibe-spec` and `vibe-flow` are multicall names for `vibe` (links created beside the binary).

### Changed

- User-facing text cites `vibe flow state set`, `vibe flow orders` and `vibe flow policy decide`
  instead of `set-state.sh`, `orders.sh`, `detect-context.sh` and `node …/cli.mjs`: the shipped
  `AGENTS.md` template and rules block, its Commands block and the `spec` skill. The write-policy
  reason strings in `flow/content/policy.json` still say `set-state.sh`: the legacy bash and Node
  twins byte-pin them, so they change when those twins retire.
- The README install section and `flow/README.md` quickstart describe the two-command install.

### Removed

- **`install.sh` installer logic** (local, `--global`, `--uninstall`, `--only`, `--platform`,
  `--with-plugins`, `--build-spec-bin`), replaced by the bootstrapper.
- **Plugin generation:** `build-plugin.sh`, `plugin/`, `plugins/vibe/`, `factory-plugin/`, the repo-root
  `.claude-plugin/`, `.factory-plugin/` and `.agents/plugins/` marketplaces (the payloads are embedded
  in the binary now), `flow/hooks/hooks.json`, `flow/reference/host-surfaces.json`, the
  `claude plugin validate` gate and the `plugin-validate` / `plugin-install` CI jobs, and the test legs
  that covered them.
- The Node engine, `flow/bin/` shim tiers, the legacy `.claude/hooks/*` adapters and `flow/scripts/*`
  stay in the tree only as the live twins that `oracles/check.sh` compares with the frozen oracles.
  Nothing that ships calls them; they are removed when the oracle freshness rule is retired.

### Migration

`vibe install --local` on a repository with a legacy `.vibe/install-manifest.json` removes the wiring
that manifest owns (`.claude/hooks/*`, its `settings.json` entries, the copied `.agents/skills/*`) and
installs the new way. The flow cursor and `docs/spec/` are never touched. Replace
`./install.sh <repo> …` in scripts with `vibe install --local`, and `./install.sh <repo> --uninstall`
with `vibe uninstall --local`. `vibe uninstall` keeps the global store (`~/.config/vibe`) and the
`vibe-spec` / `vibe-flow` links the bootstrapper made.

### Hardening wave (earlier)

A hardening wave after a full audit of the harness: verified bug fixes, mechanical
compound enforcement, a warnings relay, an honest-docs truth sweep, and a
fresh-install stranger-eval pass that hardens the no-git / no-jq / no-awk targets.

#### Changed

- **Global store safety (C0)** — retain locks while owner death is unproven, keep blocking CLI work alive with a token-checked heartbeat, and retire ownership before releasing the filesystem lock. Keep imported credentials independently named and report Codex env-remapping skips. Confine projection to resolved configured roots while preserving intentional root/internal and read-only store links.

- **`install.sh --global` is no longer Claude-only** (vibe#71): it installs the
  `spec`, `using-spec` and `vibe` skills into each selected host's own user-level
  skills dir
  (Claude `~/.claude/skills`, Codex `~/.codex/skills`, Droid `~/.factory/skills`,
  OpenCode `~/.config/opencode/skills`) and maintains one shared
  `~/.agents/AGENTS.md` block between markers. Hosts are detected (CLI on PATH or
  an existing config dir) or forced with `--host <claude|codex|droid|opencode|all>`;
  no host CLI is required, and a second run changes no file and says so. The Claude
  per-user plugin — and its doctrine hook — moved behind `--plugin`, because it
  would load the same three skills a second time. A `--global` run as root is
  refused: everything it writes must stay user-owned.
- **`using-spec` ships as its own sibling skill dir on every host** (vibe#71
  sub-gap 3): OpenCode documents skill discovery as `skills/*/SKILL.md`, a
  single-level scan, so the session-start router that used to sit nested at
  `skills/spec/using-spec/` was invisible to it. `install.sh` (local and
  `--global`), `build-plugin.sh`'s materialized Codex/Droid packages and the
  Claude plugin all place `using-spec` beside `spec` and `vibe`, and the nested
  copy is dropped so no host registers it twice.
- **Direction: v0.4 re-architecture** — three independent tools (spec, flow,
  instruct) as static Rust binaries, Claude Code + OpenCode plugins, contracts
  as the only coupling; root specs rewritten, roadmap F1–F24 authored as an
  issue set under `docs/roadmap/` and posted to GitHub: 19 of 24 features are
  live issues under epic #22, with 5 held pending architecture design.

#### Added

- **`vibe task` — task workspaces** (vibe#44, vibe#45, vibe#48, vibe#109, vibe#136,
  vibe#137): one folder per task with one git worktree per registered repository,
  all on one branch (`task/<id>` unless `--branch`), the spec folder outside every
  repository, and one flow cursor per task. `vibe task start <id> --repo <name>…
  [--from BASE] [--branch B] [--brief TEXT | --brief-file FILE]` creates it or
  completes an interrupted or partial one (vibe#109: the registry records intent
  first, a re-run resumes, `list`/`status` report an unfinished entry as
  `incomplete`), writes a generated `AGENTS.md` (with `CLAUDE.md` linked to it)
  carrying the user's global lessons (vibe#45), and with a brief seeds the flow at
  `feature.design` so the first prompt starts spec writing (vibe#136). The
  registry is `<store>/workspaces.json`; it references vibe-spec projects and never
  duplicates their checkouts. Workspaces live under `~/vibe-tasks`
  (`VIBE_WORKSPACES` overrides).
- **`vibe task list` / `vibe task status [<id>] [--json]`** (vibe#44, vibe#137):
  one row per workspace with the flow phase, the last gate event, uncommitted
  files and an advisory stale flag; `status` adds per-repository branch,
  ahead/behind and the last ledger transitions. `--json` is a versioned contract
  with a golden under `contracts/`. A broken workspace is a `problem` row, never an
  abort.
- **`vibe task remove <id>`** (vibe#44): refuses only a workspace that is mid-flow
  (or whose cursor is unreadable). Uncommitted **and git-ignored** files are named
  in a `warn:` block before they go with their worktree, and `archive` is suggested
  when task spec is among them. Registry entries that are not exactly
  `<workspaces root>/<id>` with worktrees at `<root>/<repo>`, symlinked repository
  folders and files the workspace did not create refuse before anything is deleted;
  links are removed, never followed; the branch is kept. An interrupted removal is
  finished by running it again.
- **Shorter lock holds** (vibe#44): `remove` and `archive` do their slow work under the
  per-workspace lock only and take the registry lock briefly, to read the entry and to
  drop it (refusing if it changed meanwhile), so a concurrent `task start` is not starved.
  The held-lock message names the waiting command. The ignored-files warning prints one
  line per wholly ignored folder instead of one per file. A refusal caused by a changed
  `VIBE_WORKSPACES` or `HOME` says so. `task start` seeds the cursor only when it is given
  a brief. `vibe doctor` lists `workspaces.lock` and `workspace-<id>.lock` files with their
  age, and a gated e2e test SIGKILLs a real `task start` to prove the leftover lock, the
  doctor line and the resume.
- **`vibe task archive <id>`** (vibe#48): moves spec residue — everything under the
  workspace `spec/` folder, plus uncommitted or ignored files under
  `docs/spec/features/<id>/` and `docs/superpowers/{specs,plans}/*<id>*` — into the
  main checkout's `docs/spec/archive/<id>/`, asserts that nothing is left behind and
  everything arrived, then removes the workspace. All refusals run before the first
  move; a destination collision changes nothing; a failed cross-device copy leaves
  no partial file.
- **`vibe flow …`** passes through to the flow tool, linked into `vibe` in-process
  (D20 is amended: the front door may link every tool crate; the tool crates still
  never link each other). The standalone `vibe-flow` and `vibe-spec` binaries stay.
- **Per-user commands are cwd-independent** (vibe#105): `store`, `sync`, `install`,
  `uninstall` and `doctor` are tested from a main checkout and from linked
  worktrees for identical results, idempotence, preserved user entries and no
  writes under any cwd. `vibe doctor` gains an advisory check that flags
  `CLAUDE_PROJECT_DIR` or `VIBE_ROOT` pointing at a different worktree than the
  current one.
- **Two-repository end-to-end proof** (vibe#111): a gated test (`VIBE_E2E=1`) starts
  one workspace over two repositories (one repo-first, one global-first), drives the
  flow through the gates with independent histories, per-repository failure
  surfacing and an interruption, and writes evidence to
  `target/e2e-evidence/task-two-repo.json`.

- Global store and harness projection (C0, D48): `vibe` binary (`crates/vibe`) with `store init|import-mcp|status`, `sync`, `hook session-start`, `install`, `uninstall`, `doctor` and `spec` dispatch. One store under `~/.config/vibe/` (root `AGENTS.md`, `mcp.json`, `skills/`) is projected into Claude Code, Codex, OpenCode and Factory droid through marker blocks, owned MCP entries, skills links and one user-level SessionStart hook per harness. Secrets become `${VIBE_<SERVER>_<FIELD>}` placeholders. `vibe-core` gains `dirs`, `lock`, `markers` and an order-preserving `json`; `contracts/` gains the store and state schemas; CI runs the OpenCode plugin node test on all three OSes.
- **The `vibe-spec` binary is reported, not assumed** (vibe#71): a plain
  `./install.sh --global` now prints whether `vibe-spec` is installed — and what
  still works when it is not — instead of leaving a skill that shells out to a
  missing command. `--build-spec-bin [--bin-dir DIR]` opts into building it from
  this checkout with cargo and installing it into a user-owned bin dir
  (`~/.local/bin` by default, never editing a shell profile). `doctor` reports the
  same state as `tool.vibe-spec` on both sides of the port, and the shipped `spec`
  skill states the fallback (bundled bash scripts, flat legacy roots only) instead
  of failing. No prebuilt release artifacts: the repo publishes none, and the
  installer will not fetch a binary it cannot verify.
- Spec hooks and agents (F19): `vibe-spec hook {session-start,guard,validate}`, `validate --changed|--file|--format hook`, and `vibe-spec setup [--git-hooks] [--opencode] [--agents-md]`. A shim (`spec/hooks/run-hook.sh`) wires four events into the plugin `hooks.json` and `.claude/settings.json`. The `guard` tooth blocks spec-root edits made without `Skill(spec)`, and edits under `docs/superpowers/specs/` or `plans/` made without `spec` or the matching superpowers skill (`superpowers:brainstorming`, `superpowers:writing-plans`). Agents `spec-promoter` and `spec-health` replace `spec-interviewer` and `spec-tracer`.
- Spec migration (F20): `vibe-spec init [--to <dir>]` seeds a layered spec root; `vibe-spec migrate --to <dir> [--layout layered] [--dry-run] [--check]` moves the root, rewrites legacy literals with a population assertion and reverts on failure or on newly introduced validate errors. This repo now lives under `docs/spec/`; CI runs `validate --strict` and `migrate --to docs/spec --check`.
- `vibe-spec check-drift [--pre-merge]` and `vibe-spec promote` ported (F18), with byte parity for `.spec` roots. `promote` applies `## ADDED|MODIFIED|REMOVED Requirements` deltas, prints the superpowers promotion checklist, and `promote <feature> --done` deletes the artifacts once the spec changed since the branch base.
- `vibe-spec export|import --openspec <dir>`: OpenSpec interchange; exports pass `openspec validate --strict` (CI job `openspec`).
- **A Node engine under the flow half** — `flow/engine/`, zero runtime
  dependencies, Node ≥18, exposed as the `vibe` CLI (`state`, `orders`,
  `doctrine`, `doctor`, `render`, `policy`, `hook`). Five bash scripts were
  ported to it with byte-identical output across the full matrix (5 cursor
  states x jq present/absent), and the bash originals stay as the parity oracles
  the port is tested against. The four `.claude/hooks/*.sh` are now shims over
  it, sharing one degrade policy in `.claude/hooks/_engine-hook.sh`: only exit 0
  and 2 count as verdicts, and the two hooks carrying a HARD BLOCK fall back to
  the frozen bash implementations in `flow/hooks-fallback/` rather than
  disappearing when node is absent or the engine fails.
- **Content layer (`vibe.json`)** — every injected sentence is a block authored
  once and composed into a channel, configured as data. Shipped defaults in
  `flow/content/`; a root `vibe.json` that install never rewrites overrides any
  of it. `vibe render --list` shows the resolved result, `--check` lints it, and
  `render agents-md --write` syncs the managed rules block. Every path the config
  names is confined to the repo before it is read or written.
- **Trigger-classed injection** — channels declare `level` (every turn), `edge`
  (the turn after the cursor moves) or `event` (only when something happened), so
  the transcript stops paying for the full orders on every turn. Edge detection
  is a gitignored `.vibe/last-inject` marker.
- **Write invariants as data** — `flow/content/policy.json` is read both by the
  guard that enforces them and by the `{{invariants}}` placeholder that renders
  them into `AGENTS.md`, so the prose and the enforcer cannot disagree.
- **`doctor` reports node** — `tool.node`, in both the bash and JS
  implementations. Every hook is node-first now, so its absence changes what an
  install actually enforces.
- **Single-command installer with local/global modes** — bare `bash install.sh`
  defaults to the current repo and, on a TTY, asks **local** (full per-repo install)
  vs **global** (per-user plugin). New `--local` / `--global` / `--with-plugins`
  flags; explicit-target invocations behave exactly as before.
- **Per-user Claude Code plugin + marketplace** — `build-plugin.sh` assembles a
  self-contained plugin payload (spec + vibe skills + a self-detecting, read-only
  SessionStart doctrine hook) from the canonical `spec/` + `flow/` trees, and a
  repo-root `marketplace.json` makes the repo its own marketplace
  (`claude plugin marketplace add LennardZuendorf/vibe && claude plugin install
  vibe@vibe`). A drift guard keeps the committed plugin in sync with the sources.
  The full **stateful** flow (cursor, `/flow`, guard/Stop hooks) stays a per-repo
  install; the plugin carries the portable, stateless surface everywhere.
- **Companion-plugin install** — `install.sh --with-plugins` installs superpowers
  (a feature-dev slot is ready to fill in) at user scope via the `claude` CLI,
  degrading gracefully when the CLI is absent.
- **Brief-technical-English output rule** — ASD-STE100: answer first, one idea per
  sentence, active voice, no filler. Ships as the `style.ste100` content block
  injected every turn, and is restated in the single-sourced working-model doctrine
  (emitted every session by `doctrine.sh` / the SessionStart hook). Not a plugin
  dependency.
- **doctor instruction-coverage** now counts the per-user plugin as a third doctrine
  carrier (alongside the AGENTS.md block and a wired SessionStart hook).
- **Compound-enforcement gate** — `spec/scripts/check-drift.sh` (CI-wired after
  `validate.sh`) fails when a merged feature has no row in the root `.spec/plan.md`
  and errors on hand-written test-assertion counts (counts must come from the
  runner, never be typed by hand); lingering `NOT STARTED` units in live feature
  plans are flagged as warnings (they are legitimate mid-flight).
- **flow-mvp feature (the personal operating layer)** — precedence + delegation
  contract blocks, the hybrid plan grammar, auto-advance with two edge-keyed gates,
  the `quick.compound` lessons path, two impl modes, caveman demoted to vocabulary,
  and the first promoted `Stop` predicate: the evidence-receipt verify tooth. Merged
  in PR #14; its overdue compound was completed in this wave.
- **Warnings relay** — flow warnings (auto-advance nudges, exit-predicate smells)
  are surfaced back at the next prompt instead of being lost mid-turn.
- **Target-neutral instruction payload** — the `AGENTS.md` managed block that
  installs into targets now carries only the harness contract (session start,
  driving the flow, write invariants, precedence, commands, degrade notes) with
  no vibe repo identity; the dogfood guide lives outside the markers as this
  repo's own prose. A parity test pins the repo's managed block byte-identical
  to the shipped template so the two can never drift apart again.
- **Skill registration on install** — `install.sh` now symlinks
  `.claude/skills/{spec,vibe}` in targets (per half; never clobbering user
  entries) so `/spec` and the `vibe` skill actually exist where the docs say;
  uninstall removes exactly those links and prunes an emptied dir.
- **Bash write sniffer (warn-only)** — the PreToolUse guard now also watches
  Bash commands for write-shaped operations against the three guarded path
  classes and surfaces a warning through the relay; file-tool blocks are
  unchanged and the sniffer never blocks (heuristic, false positives possible).
- **No-jq stop tooth** — the evidence-receipt `Stop` gate now works identically
  with or without jq (sed cursor fallback), closing the silent-disarm gap; the
  README enforcement table states the remaining honesty caveats explicitly
  (hard blocks intercept file-tool calls only; `set-state.sh` is a writer, not
  a gate).

#### Simplified

- **"Caveman" retired as the name of the style** — the shipped doctrine, the
  `AGENTS.md` template, the README, and the installer now name the ASD-STE100 rule
  directly. A suite guard pins every shipped style surface against the word
  returning.
- **Caveman levels → one style note** — the per-state `caveman` levels
  (`lite`/`full`/`ultra`), the `caveman_levels`/`safety_carveouts` machine blocks,
  and the `check-skills.sh caveman` fallback are gone. A single top-level `style`
  note in `state-machine.json` now governs output density for every state:
  compress receipts and summaries, but security warnings and irreversible-action
  confirmations stay in full prose and reasoning depth is never reduced.
- **`amend` folded into precedence** — the `amend` modifier state, the `modifiers`
  array, and `amend.md` are removed. A scope edit is not a state: edit within the
  current state's write surface and stay put; `set-state.sh idle` still aborts.
- **`strategy.compound` / `quick.compound` → conditional steps** — the two dead
  compound states are removed. The optional durable-lesson step now runs inline at
  the end of `strategy.spec` and `quick.verify` (append to `.spec/lessons.md` +
  `regen-active-rules.sh` before going idle). `feature.compound` is unchanged.
  The lessons.md write guard now allows those two flow-end states. The machine
  drops from 16 to 13 state entries (12 non-idle states).
- **Plan-template grammar relaxed** — the per-unit **Interfaces** and **Steps**
  blocks in `feature-plan.md` are marked handover-mode-only; interactive impl may
  omit them and drive units from the core blocks (Goal / Requirements / Files /
  Test scenarios / Verification).

#### Fixed

- **`merge-agents.sh link` never rewrites a symlink that points elsewhere** — an
  adapter such as `CLAUDE.md` that already links to another file was silently
  relinked to `AGENTS.md`. It now exits 1 and leaves the link, the same as for a
  real file; `flow/setup.md` says so. (review-hardening/3)
- **Managed AGENTS.md writes keep a symlink a symlink** — `merge-agents.sh`
  (merge, unmerge, rules seed) and `regen-active-rules.sh` wrote with temp +
  rename onto the link path, which replaced a symlinked `AGENTS.md` with a
  regular file, and followed a link to a file outside the repo. A new
  `flow/scripts/lib/resolve-target.sh` resolves the physical target; writes land
  beside it, and a dangling or outside-repo link is refused with exit 1 and
  nothing written. (review-hardening/4)
- **Uninstall keeps a symlinked `AGENTS.md` and its target file** — when
  `unmerge` left no user content, it deleted the real file and the link. Merge
  never creates that link and refuses a dangling one, so both were the user's.
  `unmerge` now strips the blocks through the link and keeps both; a regular
  vibe-created stub is still removed. (review-hardening/4)
- **The plugin SessionStart hook fires only where the flow is installed, once (review-hardening/7)** — it emitted the doctrine in every `docs/spec` repo and again beside a repo-local hook. It now stays silent unless `.agents/skills/vibe/state-machine.json` exists, and defers to a wired repo-local `session-start-doctrine` hook whose engine answers a probe. `plugin/hooks/session-start.sh` is regenerated by `build-plugin.sh`.
- **The flow guard sees MultiEdit (review-hardening/19)** — the PreToolUse matcher was `Edit|Write|NotebookEdit|Bash`, so a `MultiEdit` write skipped the write-invariant guard. `merge-settings.sh` and this repo's `.claude/settings.json` now ship `Edit|Write|MultiEdit|NotebookEdit|Bash`; a re-merge upgrades an older matcher in place. `AGENTS.md`, its install template and `flow/README.md` now list `MultiEdit` among the file tools the guard intercepts. The adapters legs that send a `MultiEdit` payload point the guard at their sandbox with `CLAUDE_PROJECT_DIR`, so they read the sandbox cursor, not the caller's. The no-node guard fallback's banner no longer calls it a frozen verbatim copy: it names the byte-frozen original under `oracles/` and lists the edits since.
- **The no-node policy fallback decides like the engine (review-hardening/6)** — `detect-context.sh` now normalises a path (empty and `.` segments, `..`, trailing `/`, a newline) before its case patterns, so `docs/spec//lessons.md` and `docs/spec/x/../lessons.md` block without node as they do with it; the engine glob matches across a newline like bash `case`. The differential matrix derives alias spellings of every guarded path.
- **Cursor writers refuse invalid state (review-hardening/5)** — `set-state.sh` and `vibe state set` both validate their arguments with one rule: a state holding a pattern character (`idle|x`) or a feature holding a control byte, `"` or `\` exits 1 and leaves the cursor untouched; an invalid feature already in the cursor is dropped to null instead of re-emitted.
- **The dropped-feature parity test checks the drop (review-hardening/5)** — the fixture `an invalid carried feature is dropped to null by both writers` only compared the two writers' cursor bytes, so it stayed green when both carried the bad feature. It now asserts `feature` is null and the `ignoring an invalid feature` WARN on each leg.
- **Both cursor writers carry a feature by one rule (review-hardening/5)** — `set-state.sh` read the carried feature with `jq -r`, so a number or `true` came back as the string `"5"` or `"true"`, `false` and the string `"null"` read as no feature, a trailing newline was trimmed away, and an empty string warned. It now classifies the value as `vibe state set` does: missing, null or `""` carry nothing silently; any other non-string, or a string that fails the feature check, is dropped to null with one WARN; a valid string, `"null"` included, carries. The parity fixtures assert the carried value and the WARN on both legs.
- **Content reads stay inside the repo physically** — `confinePath` was
  lexical, so a `.vibe/blocks` file or directory, a `blocks.*.file`, a
  `sources.lessons`, or the legacy `.spec/lessons.md` fallback that was a symlink
  to an outside file injected that file into every prompt. The new
  `confineRealWhy` checks the resolved real path; refused paths are reported as
  errors that `render --check` exits non-zero on. In-repo symlinks still work,
  and an absent lessons file stays silent (review-hardening/11).
- **`render --write` writes through in-repo symlinks** — the write
  target was confined lexically and renamed onto the configured path, so a
  symlinked document (or one under a linked directory) was either replaced by a
  regular file or written outside the repo. The target now resolves through
  `confineRealWhy`: an in-repo link is written through and stays a link; an
  outside or dangling link is refused with exit 1. The temp file beside the
  target gets an unpredictable name and is opened exclusively (`wx`), so a link a
  repo plants at the temp name is never followed (review-hardening/12).
- **The spec hook shim keeps a guard block without a temp file** — `spec/hooks/run-hook.sh` `guard` keeps a real `blocked:` exit 2 when the temp directory is missing. The shim captures stderr with a descriptor swap and no longer creates a temp file; `spec/tests/hooks.sh` checks that with a probe binary that counts temp files while it runs. (review-hardening/17)
- **Test scratch is reaped, not leaked** — every `cargo test` process left one
  directory per test case in `TMPDIR` forever (14 500 of them, 4.3 GiB, after a day
  of worker runs). Test helpers now build scratch through
  `vibe_core::testscratch::scratch`, whose first call in a process sweeps `vibe-*`
  entries idle for over six hours, skipping this process's own and anything that
  cannot be read.

- **The hard blocks survive a node-less target** — the hook shims were
  `command -v node || exit 0`, so a machine without node silently lost the
  PreToolUse write guard and the Stop evidence gate, while the docs still called
  both hard blocks. They now fall back to `flow/hooks-fallback/`. A
  present-but-broken engine used to print a raw Node stack trace on every prompt
  and tool call while the guard failed open; only exit 0 and 2 are treated as
  verdicts now.
- **install.sh tells the truth about what it did** — `merge-settings.sh` returned
  0 on its jq-less degrade, so the "hooks are wired" banner printed over a target
  with no `settings.json` and every enforcement tooth inert. It exits 3 now and
  the banner reads it. A flow-only install also no longer claims the spec half it
  did not install.
- **`--only spec --only flow` installed nothing** behind a success banner; the
  flag is last-wins now.
- **`--global` via `curl | bash`** registered the plugin marketplace at the
  bootstrap temp directory that install.sh's own EXIT trap then deleted.
- **`regen-active-rules.sh` self-locates** like its sibling scripts. On a target
  with no `.git`/`.spec` its fallback resolved to `.agents/skills`, so it warned
  about three absent files and regenerated nothing while exiting 0.
- **Config paths are confined to the repo** — `vibe.json` is repository content,
  and an unconfined `blocks.*.file`, `sources.*` or `write.file` could read any
  user-readable file into every turn's prompt, or write outside the tree.
- **A `**` in a policy pattern no longer hangs the guard** — consecutive
  wildcards compiled to catastrophic backtracking on the in-process PreToolUse
  path, which has no timeout. Paths are also normalized first, so
  `.spec/./lessons.md` cannot walk around a hard block.
- **The Stop gate stops shelling out to git on every Stop** — `git status
  --porcelain -uall` ran in every state, though only two predicates read the
  tree; on a large un-ignored tree that could exceed the hook's 10s timeout, and
  a killed Stop hook does not block.
- **`renderBlock` neutralizes a body line that is its own marker**, which
  otherwise ended the managed region early and stranded the rest as permanent
  document content.
- **The plugin's stray-artifact guard was vacuous** — plain `find` never descends
  the skill symlinks that `claude plugin install` dereferences; it now asks git
  what a marketplace fetch actually delivers. `build-plugin.sh` also reads its
  version from `package.json` (it had drifted to 0.2.0 against 0.3.0-dev, and
  `--check` pinned the stale value) and deletes exactly what it generated instead
  of `rm -rf`-ing two shared directories.
- **`scrub_source_only` drops `warnings.log`** — a dirty source checkout shipped
  its own runtime relay spool into every target, where uninstall could never
  remove it.
- **The unmerge path has no early-exit reader left** — `diff -q` on two
  process substitutions could SIGPIPE the `normalize()` pipeline, which surfaced
  as an intermittent `sed: … Broken pipe` CI failure of the "stderr clean"
  assertions.
- **Install-model-agnostic skill paths** — skill files referenced the validator as
  a hard-coded `.agents/skills/spec/scripts/validate.sh` (plus a `~/.agents/…` global
  enumeration), which only resolves in the vendored install and breaks under a
  global/plugin layout. Per agentskills.io, SKILL.md / phase files now reference
  `scripts/validate.sh` skill-relative (or `/spec validate` cross-skill), guarded
  against regression in the spec and flow suites.
- Verified bugs across the flow engine, installer, and spec skill (see the branch
  review).
- **Stranger-eval hardening (fresh no-git / no-jq / no-awk targets)** — a wave of
  fixes reproduced by installing into a bare `mktemp -d` and running a docs-only
  agent against it:
  - `orders.sh` falls back to a jq-free cursor reader, so per-turn orders still
    route to the current state on a target without jq;
  - `doctor.sh` reports the flow cursor honestly in that same no-jq case;
  - `set-state.sh`'s jq-free state validation rejects machine meta-keys (`style`,
    `version`) instead of accepting them as states;
  - the SF12 frontmatter check drops a GNU-awk-ism for portable awk;
  - `install.sh --uninstall` inverts the copy **per file** for the shared
    `.agents/skills/{spec,vibe}` dirs — user files dropped inside survive, the
    shipped payload is removed, and emptied dirs are pruned — instead of a blanket
    `rm -rf` of the shared dir;
  - uninstall unwires `.claude/settings.json` **before** deleting the hook scripts
    it references; on a no-jq target it leaves the scripts in place (no dead refs)
    and prints the manual step;
  - `merge-agents.sh` locates markers with `grep -n` + `sed` instead of awk, so
    unmerge strips both managed blocks on an awk-less target;
  - unmerge also removes the stranded vibe-branded title line, so a vibe-created
    `AGENTS.md` leaves no orphan behind.
- **Spec-skill style unification** — the spec skill's own leftover `caveman`
  config key and output-profile plumbing are removed; output density is governed
  by the flow's single style note everywhere.
- **Doc truth sweep** — retired the plugin-era claims (`.claude-plugin/plugin.json`
  + `hooks.json`); the live Claude wiring is `.claude/settings.json`. Corrected
  stale `tests/{spec,flow,adapters}/run.sh` paths to the split layout
  (`spec/tests/`, `flow/tests/`, `flow/tests/adapters/`). Removed hand-written
  assertion counts from the README and specs. Marked the never-shipped
  `examples/todo-api` sample and the manual gh-metadata step as deferred. Retired a
  drifting hand-maintained state table in favour of pointing at the canonical
  `flow/state-machine.json`.
- **Uninstall never deletes the vibe source or outside the target** —
  `install.sh --uninstall` refuses to run in the vibe source repo (also through
  a symlink or with `--dry-run`) and in any other vibe checkout, recognised by
  its top-level `flow/state-machine.json` and `spec/SKILL.md`; a local install
  there is refused too. `SRC` and `TARGET` are physical paths. Uninstall never
  deletes through a symlinked skill dir, subdirectory or ancestor (`.agents`,
  `.agents/skills`, `.claude`, `.claude-plugin`, `.vibe`) that resolves outside
  the target or into a vibe checkout vendored inside it; each is left alone with
  a warning. The vendored checkout is protected whichever vibe copy runs the
  uninstall: it is recognised by the same two top-level markers. `--yes` never deletes the cursor, warnings log, receipts or
  `.vibe/last-inject` through such a link (review-hardening/1).
- **Jq-less plugin retirement reads the first key** — without jq,
  `retire_vibe_plugin_manifest` retires a manifest only when `name` is the first
  key and its value is `vibe`, so a nested `author.name` no longer decides; a
  manifest whose first key is not `name` is kept (review-hardening/2).
- **Install continues past a refused AGENTS.md merge** — a `merge-agents.sh`
  refusal (reversed markers) is a warning, `AGENTS.md not merged`, and the
  render, adapter and banner steps still run. A held adapter link names the
  file it points at instead of guessing `real file?` (review-hardening/16).
- **Every uninstall delete stays inside the target** — the host-surface
  removals (manifest file and link rows, the no-manifest source-walk fallback,
  the marketplace files), the install-manifest delete and every empty-dir prune
  or `rmdir` now skip a path whose parent resolves outside the target or into
  the vibe source, with a `WARN` (a skip line under `--dry-run`); prunes skip
  silently. A symlinked `.gitignore` is no longer replaced by a regular file:
  uninstall leaves it alone and names the vibe lines to remove by hand
  (review-hardening/15).
- **`--uninstall --only spec` no longer rewrites a manifest outside the
  target** — the half-uninstall prunes dead records from
  `.vibe/install-manifest.json`, and that rewrite followed a symlinked `.vibe`
  into another tree. It now takes the full uninstall's guard: a `WARN` names the
  manifest and leaves it byte-identical (review-hardening/15).
- **The `--only spec` manifest-prune test pins its host set** — the adapters
  case `(e2)` installed with no `--platform`, so host detection read the
  ambient PATH and the precondition failed on a runner without the `claude`
  CLI. It now installs with `--platform claude` (review-hardening/15).
- **The engine Stop gate reads every changed path, and only the project's**
  (review-hardening/9) — it read `git status --porcelain`, whose C-quoted names
  (a space, a non-ASCII byte, a newline, a renamed file) never matched a file on
  disk, and whose toplevel-relative paths missed every change in a project below
  the git root. A stale receipt passed in both cases. It now reads
  `--porcelain -z -uall -- .`, strips the `rev-parse --show-prefix`, and blocks
  when a changed path cannot be stat'ed for any reason but "not found", or
  when a not-found name decoded to U+FFFD. The no-node fallback still skips
  those paths (ELOOP, EACCES) and judges a non-UTF-8 name by its raw bytes;
  `parity.test.mjs` pins each case as a KNOWN DIVERGENCE. The engine suite
  deletes an ambient `GIT_DIR`, `GIT_WORK_TREE` and `GIT_INDEX_FILE`, so its git
  fixtures never act on the repo of a hook that runs it.
- **The engine suite ignores env-injected git config** — `run.mjs` redirected
  the config files but kept `GIT_CONFIG_PARAMETERS` (exported by `git -c` to
  hooks) and `GIT_CONFIG_COUNT` with `GIT_CONFIG_KEY_n`/`GIT_CONFIG_VALUE_n`. One
  carrying `status.showUntrackedFiles=all` turned the untracked-directory pins
  falsely red. It now deletes them. `parity.test.mjs` runs the pin under each
  injection and checks every deleted variable by name. (review-hardening/9)
- **The gate's rename-origin read is tested (review-hardening/9)** — no test
  gave a rename record a second record after it, so removing the origin step
  from `decodePorcelainZ` or `skip_origin=1` from `stop-gate.sh` stayed green.
  `hook.test.mjs` now feeds `R `, `RD`, ` R` and `C ` records whose misread
  origin would either swallow the next stale record or name a stale file, and
  pins `ENOTDIR` as a gone path; `parity.test.mjs` runs the same rename, ` R`,
  `RD` and rename-then-stale shapes on real git through the engine, the live
  fallback and the frozen oracle.
- **The no-node Stop gate fallback reads every changed path, and only the
  project's** (review-hardening/10) — `flow/hooks-fallback/stop-gate.sh` had the
  same quoting and nested-project holes as the engine. Its staleness scan now
  reads `git status --porcelain -z -- .` through `read -d ''`, strips the project
  prefix, skips a rename's origin field, and excludes the inject marker and the
  warnings log as the engine does. A project the outer repo does not track at all
  arrives as one `?? sub/` record whose stripped path is empty; the fallback
  compares that project directory and names it `.` instead of passing (it still
  has no `-uall`, so an in-place edit deep inside such a project passes, as for
  any wholly-untracked directory). It is no longer the parity oracle: the frozen
  copy under `oracles/` is, and the engine, the fallback and the oracle run side
  by side in `parity.test.mjs`.
- **The Rust ports inherit the hardened gate and content rules
  (review-hardening/14)** — `docs/spec/tech/rust/rust-parity-pins.md` now states
  the engine Stop gate's `-z` project-scoped scan, the bash fallback's three
  pinned divergences, and physical content confinement, for F6 and F11 to keep.
  `docs/spec/lessons.md` records what the port taught, the `AGENTS.md`
  active-rules digest is regenerated, and the root plan row reads DONE.

### skill-revision

- Track A (spec skill): the description passes the validator (498 chars, no angle brackets) and the frontmatter keeps only keys a harness reads; the skill gains `<SUBAGENT-STOP>`, a core principle, a **Not for** line and routing rows for modes that exist (`audit` is gone); it names `<root>` instead of a fixed path, teaches the layered layout (`reference/layered.md`), says "vibe-spec is not installed" instead of "build it", and moves config (one file, `.vibe/spec.json`), `/spec setup` and the flat templates to `reference/setup.md`; one 7-step wrap-up sequence; `spec-promoter` never waits for a human and reports a `STATUS:` line; `spec-health` reports the real JSON fields; the pressure harness seeds with `vibe-spec init` and scores six near-misses; selection evals and pressure records ship with the skill (skill-revision/2-7).
- Track B (spec guides and references): the fallback feature guide, root strategy guide, reference templates and `spec/` README and AGENTS now match v0.4 and the validator; `tests/skills/cases/spec-docs.sh` pins them, including a docs-to-validator fixture (skill-revision/8-11).
- Track C (`vibe-spec`): `-h`/`--help` on `list-specs`, `lessons-for`, `scan-merges` and `promote`; usage errors on those exit 2; a missing root or lessons file is named on stderr; `lessons-for` matches whole tags; `init` seeds the lesson format and a plan without a backlog; `check-drift` reads the notes a layered plan lists; the SessionStart router is silent without a spec root (skill-revision/12-17).
- Track D (flow skill): pending (skill-revision/18-24).
- Track E (shipped instructions and repo docs): neutral delegation defaults with the maintainer policy in `vibe.json`; true gate and validate facts in the AGENTS.md template; README, AGENTS, flow README and flow AGENTS state the v0.4 tree (skill-revision/25-27).
- Tail (`flow/setup.md`): pending (skill-revision/28, conditional).
- Close (consistency sweep, final verification, compound): pending (skill-revision/29-31).

### plugin-defaults

- `vibe install` now installs the flow's declared plugins from the official
  `claude-plugins-official` marketplace: `feature-dev` and `superpowers` on
  Claude, `superpowers` on Codex, Droid and OMP, at user scope and alongside
  vibe's own plugin. A cloud or CI container gets them without a manual
  `/plugin` step, so the flow's `superpowers:` delegations resolve.
- `--plugin <ID>` (repeatable) picks the set and `--no-plugins` installs none;
  `store.json` `"plugins": {"install": [...]}` does the same persistently, with
  an empty array meaning none. CLI beats the store, the store beats the host
  default.
- `vibe doctor` reports `plugin-installed`, `plugin-missing` (with the
  `vibe install --<host>` fix) and `plugin-unsupported` per host, from the
  host's own `plugin list`. OpenCode and Hermes plan nothing and say why:
  `opencode plugin add` takes an npm/git JS plugin, and Hermes needs
  `plugin.yaml` or a portable `plugin.json`.
- `vibe uninstall` removes the recorded extras and never the official
  marketplace, which may predate vibe and serve other plugins.

## [0.1.0] - 2026-07-03

First public release of vibe — a self-hosting bash/Markdown/JSON workflow harness.

### Added

- **Spec framework** — the `.spec/` four-layer memory model (product, tech,
  design, plan, plus lessons and branch-scoped `features/`), the bundled `spec`
  skill, and `validate.sh` consistency checks.
- **Vibe flow** — a 15-state workflow state machine with the `vibe` skill
  router, per-turn order injection (decisions D8–D12), and graceful degradation
  when optional skills are absent.
- **AGENTS.md provisioning** — instruction template, marker-bounded merge that
  preserves user content, and adapter symlinks (`CLAUDE.md`, `WARP.md`).
- **Claude Code adapter** — a plugin plus three hooks: inject
  (UserPromptSubmit), guard (PreToolUse), and gate (Stop).
- **Monorepo split** — canonical `spec/` and `flow/` halves with compatibility
  symlinks under `.agents/skills/`.
- **Install tooling** — `install.sh` with `--only`, `--dry-run`, and
  `--uninstall`, a `doctor.sh` health check, and a `deps.json` manifest.

[Unreleased]: https://github.com/LennardZuendorf/vibe/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/LennardZuendorf/vibe/releases/tag/v0.4.0
[0.1.0]: https://github.com/LennardZuendorf/vibe/releases/tag/v0.1.0
