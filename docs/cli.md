# CLI reference

The full command guide for Vibe Kit. The [README](../README.md) is the short version.

## Four concerns, one binary

`vibe` is the front door. Each concern has its own command, its own data and a narrow contract to the others, so you can adopt one without adopting all four.

### Memory — `vibe spec`

The spec is the project's durable brain: `product.md`, `tech.md`, `design.md`, `plan.md` and `lessons.md` under `docs/spec/`, with typed feature notes beside them. Agents read decisions instead of rediscovering them, and the validator keeps links, frontmatter and required sections honest.

```bash
vibe spec project init --mode repo-first   # specs live beside the code
vibe spec init                             # seed the four hubs and lessons
vibe spec validate --strict                # fail on structure, links or drift
vibe spec mcp --stdio                      # serve the spec to any MCP client
```

`--mode global-first` keeps the same tree outside your checkouts and shares it across clones and worktrees. The spec is Markdown with frontmatter, so it reviews like code.

### Flow — `vibe flow`

The flow is a 13-state machine. Every state names the skill it hands to, the delegates it may call, the files it may write and the states it may move to. Most edges advance automatically; `strategy.brainstorm → strategy.spec`, `feature.plan → feature.impl` and `feature.verify → feature.compound` are gated and need an explicit confirm token.

```bash
/flow feature.design my-feature   # in your agent: start and name a feature
vibe flow status                  # state, next, delegate, tier, artifact
vibe flow orders                  # what this state asks for, right now
vibe flow state set idle          # abort — always legal
```

Hooks fire at session start, on every prompt, on guarded tool calls and on stop. Every turn, two byte-stable lines name the state and its transition command; the full orders arrive on the turn after the cursor moves. If a compaction or a missed turn loses them, `vibe flow orders` recovers them. The write guard covers `(Edit/Write/MultiEdit/NotebookEdit/Bash)`; on `Bash` it warns, on file edits it can block.

### Config — `vibe install` and `vibe config sync`

One user-level store at `~/.config/vibe` holds the root `AGENTS.md`, your MCP server definitions and your skills. `vibe install` projects them into each host in that host's native form — a plugin, a config block, a small hook shim — and `vibe config sync` re-projects after you edit the source. Imported MCP secrets become `${PLACEHOLDER}` references instead of being copied into the store.

```bash
vibe install                 # every detected host, global scope
vibe install --local         # this repository only
vibe config sync             # after editing the store
vibe config status           # drift, skips and conflicts, per host
```

Agents get the same model from the `vibe:config` skill: edit the store, then `vibe config sync`; a host's own config file is never the place to edit, because the next sync overwrites it and `status` then reports drift the user never caused.

### Tasks — `vibe task`

One task gets one folder: a git worktree per repository, all on one branch, a task-level `AGENTS.md`, and a single flow cursor. Work that is interrupted resumes instead of restarting, and the main checkout is never half-finished.

```bash
vibe task start login-fix --repo api --repo web --brief "Fix the login redirect"
vibe task list
vibe task status login-fix
vibe task archive login-fix   # keep the spec files, remove the workspace
```

Workspaces live under `~/vibe-tasks`. `vibe task remove` refuses a workspace that is mid-flow and names every unsaved file before it deletes anything.

## Shipped and working today

The first release is `v0.4.0`, published 2026-12-02: prebuilt tarballs for macOS and Linux on x86_64 and aarch64, `SHA256SUMS` beside them, and a one-line installer verified end to end.

Everything below is in that release and tested on `main`:

- `vibe install`, `vibe uninstall` and `vibe doctor` across six hosts, at global and repository scope.
- `vibe spec` — project registration, spec seeding, strict validation, MCP stdio, drift checks and feature promotion.
- `vibe flow` — the cursor, the state machine, per-turn orders, write policy and hooks.
- `vibe task` — multi-repository task workspaces with one branch and one cursor.
- `vibe config` — one store for instructions, MCP servers and skills, projected into every host.

Not shipped yet: budgeted instruction tiers (`instruct`) `[ PLANNED ]` and Windows builds. They are named here so nobody installs this expecting them.

## Questions

**Do I have to adopt all four concerns?**
No. The concerns share a binary, not a requirement: `vibe spec`, `vibe flow` and `vibe install` each stand alone. Task workspaces use the project registry that `vibe spec project init` creates.

**Does this only work with Claude Code?**
No. Claude Code, Codex, Factory Droid, OpenCode, Hermes and OMP are wired directly. Any other agent that reads `AGENTS.md` gets the rules as prose, and the spec and flow CLIs work from any shell.

**Where does my data live?**
The shared store is `~/.config/vibe`, project memory is `docs/spec/`, runtime state is `.vibe/run/`, and task workspaces are `~/vibe-tasks`. All local, with no account and no sync service.

**How do I get rid of it?**
`vibe uninstall` reverses exactly what `vibe install` recorded and leaves the store, `docs/spec/` and your agent's own configuration alone. Remove the store directory afterwards if you want that gone too.

## Install

### One line

```bash
curl -fsSL https://raw.githubusercontent.com/LennardZuendorf/vibe/v0.4.0/install.sh | sh
vibe install
```

`install.sh` is a POSIX `sh` bootstrapper. It downloads the tarball for your platform, checks it against `SHA256SUMS`, and installs `vibe` into `~/.local/bin` (`--bin-dir` changes the target). It links `vibe-spec` and `vibe-flow` beside it as compatibility symlinks to the same binary, so older instructions keep working.

The bootstrapper installs the binary and nothing else: it never edits agent configuration and never runs what it downloaded. `vibe install` is the step that does the wiring.

### Homebrew

`vibe-kit` is published to the tap:

```bash
brew install LennardZuendorf/tap/vibe-kit
vibe install
```

The formula installs the `vibe` binary. `vibe install` is still the step that wires your agents.

### From source

```bash
git clone https://github.com/LennardZuendorf/vibe
cd vibe
cargo install --locked --path crates/vibe
vibe --version           # confirms the install
```

`vibe-spec --version` works once the bootstrapper has linked it.

The bootstrapper can also build from source: `./install.sh --from-source`.

### Requirements

macOS or Linux, x86_64 or aarch64; Windows is not supported yet. `git` is needed for repository-scoped work. Building from source needs Rust 1.88.

## Development

```bash
cargo build -p vibe     # the single binary
bash tests/run.sh       # the full suite; must reach ALL SUITES PASSED
```

The suite covers the spec, flow, adapters, hook shims, engine, oracles, contracts, literal checks, skills, bootstrap, release and live `vibe-spec` checks. CI runs it on Linux and macOS, alongside `shellcheck`, strict spec validation and drift checks.

To run one group of suites — what CI does, so no single job is the queue's bottleneck — set `VIBE_SUITES` to any subset of those names:

```bash
VIBE_SUITES="flow adapters hookshim" bash tests/run.sh   # one shard
```

A shard prints its selection in the header, reports `ALL SHARD SUITES PASSED`, and
skips the live `vibe-spec` checks (CI runs those in its own `spec — validate` job).
An unknown suite name exits 2, so a typo cannot quietly pass by running nothing.
