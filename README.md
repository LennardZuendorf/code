<div align="center">

<img src="docs/img/logo.svg" alt="Vibe Kit" width="360">

### Spec-first structure for coding with agents.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust 1.88+](https://img.shields.io/badge/Rust-1.88%2B-000000?logo=rust&logoColor=white)](#install)
[![built with](https://img.shields.io/badge/built%20with-Rust%20%2B%20bash-informational)](#install)

[![CI](https://github.com/LennardZuendorf/vibe/actions/workflows/ci.yml/badge.svg)](https://github.com/LennardZuendorf/vibe/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/LennardZuendorf/vibe?label=release)](https://github.com/LennardZuendorf/vibe/releases)

[Quick start](#quick-start) · [Install](#install) · [Documentation](#documentation) · [Changelog](CHANGELOG.md)

</div>

---

Your coding agent is brilliant for one session and amnesiac by the next. Vibe Kit gives it a memory that survives the session, a workflow it cannot quietly skip, and one set of instructions that follows it into every agent you use.

One binary. Four concerns. Six hosts. Everything runs on your machine.

**Key Features:**
- **Memory that outlives the session** — `docs/spec/` holds the product, technical, design and delivery decisions, plus the lessons learned, so every session starts from what the project already knows.
- **A flow with teeth** — a 13-state machine from design to compound. Gated edges wait for an explicit confirm, and hooks guard the write invariants instead of trusting the prompt.
- **Steering, not prompting** — one store of instructions, MCP servers and skills, projected into each host's native configuration. Every turn carries the current state and the next command.
- **One workspace per task** — `vibe task` cuts a worktree per repository, one branch, one brief and one flow cursor, so interrupted work resumes instead of restarting.
- **Six hosts, one install** — Claude Code, Codex, Factory Droid, OpenCode, Hermes and OMP, wired by the same binary and the same command.
- **Local-first and inspectable** — no account and no service. Specs and state are files in your repo, and the source is MIT.

## Quick Start

```bash
# 1. Install the released binary (macOS or Linux, x86_64 or aarch64)
curl -fsSL https://raw.githubusercontent.com/LennardZuendorf/vibe/v0.4.0/install.sh | sh

# 2. Wire vibe into every agent it detects
vibe install

# 3. Give the project a memory
cd your-repo
vibe spec project init --mode repo-first
vibe spec init

# 4. Check the wiring
vibe doctor

# 5. Start a feature in your agent
/flow feature.design my-feature
```

That is the whole loop: install once, wire the agents you already use, give the repository a spec, and let the flow drive the work. `vibe doctor` tells you what is connected and what is missing; `vibe flow status` tells you where the work stands.

## Why Vibe Kit?

Every agent can write code now. Almost none of them can remember why the code looks the way it does. The usual fixes — a longer prompt, a rules file per tool, a planning document nobody updates — all depend on the model choosing to cooperate.

Vibe Kit makes that structure part of the toolchain instead of the conversation:

- **Prompts fade. Specs persist.** A decision written into `docs/spec/` is still there next week, in every host, in a form a reviewer can read and a validator can check.
- **Advice is optional. A state machine is not.** The flow decides which skill runs next, what it may write and when a gate opens. A skipped step is visible, not silent.
- **A pile of plugins becomes one product.** One binary installs, one version reports, one command wires every host. `vibe-spec` and `vibe-flow` remain as compatibility names, not separate releases.
- **Your repo stays yours.** Specs, state and instructions are plain files under version control. Nothing is hosted, and nothing leaves the machine.

## Shipped and working today

The first release is `v0.4.0`, published 2026-12-02: prebuilt tarballs for macOS and Linux on x86_64 and aarch64, `SHA256SUMS` beside them, and a one-line installer verified end to end.

Everything below is in that release and tested on `main`:

- `vibe install`, `vibe uninstall` and `vibe doctor` across six hosts, at global and repository scope.
- `vibe spec` — project registration, spec seeding, strict validation, MCP stdio, drift checks and feature promotion.
- `vibe flow` — the cursor, the state machine, per-turn orders, write policy and hooks.
- `vibe task` — multi-repository task workspaces with one branch and one cursor.
- `vibe config` — one store for instructions, MCP servers and skills, projected into every host.

Not shipped yet: budgeted instruction tiers (`instruct`), Windows builds, and a published Homebrew formula. They are named here so nobody installs this expecting them.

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

The flow is a 13-state machine. Every state names the skill it hands to, the delegates it may call, the files it may write and the states it may move to. Most edges advance automatically; `feature.plan → feature.impl` and `feature.verify → feature.compound` are gated and need an explicit confirm token.

```bash
/flow feature.design my-feature   # in your agent: start and name a feature
vibe flow status                  # state, next, delegate, tier, artifact
vibe flow orders                  # what this state asks for, right now
vibe flow state set idle          # abort — always legal
```

Hooks fire at session start, on every prompt, on guarded tool calls and on stop. Every turn, two byte-stable lines name the state and its transition command; the full orders arrive on the turn after the cursor moves. If a compaction or a missed turn loses them, `vibe flow orders` recovers them. The write guard covers `(Edit/Write/MultiEdit/NotebookEdit/Bash)`; on `Bash` it warns, on file edits it can block.

### Steering — `vibe install` and `vibe config sync`

One user-level store at `~/.config/vibe` holds the root `AGENTS.md`, your MCP server definitions and your skills. `vibe install` projects them into each host in that host's native form — a plugin, a config block, a small hook shim — and `vibe config sync` re-projects after you edit the source. Imported MCP secrets become `${PLACEHOLDER}` references instead of being copied into the store.

```bash
vibe install                 # every detected host, global scope
vibe install --local         # this repository only
vibe config sync             # after editing the store
vibe config status           # drift, skips and conflicts, per host
```

### Tasks — `vibe task`

One task gets one folder: a git worktree per repository, all on one branch, a task-level `AGENTS.md`, and a single flow cursor. Work that is interrupted resumes instead of restarting, and the main checkout is never half-finished.

**The plugins the flow delegates to.** `vibe install` also adds `feature-dev` and `superpowers` from Anthropic's `claude-plugins-official` marketplace — both on Claude, `superpowers` on Codex, Droid and OMP — because the flow delegates to them by name, and a fresh container has neither. Pick your own set with `--plugin <id>` (repeatable) or `--no-plugins`, or pin it in `store.json` as `{"plugins": {"install": ["superpowers"]}}`: the CLI wins over the store, which wins over the per-host default. `vibe doctor` names each expected plugin as installed or missing, and `vibe uninstall` removes only what it installed, never the marketplace itself. The host-by-host table, and why OpenCode and Hermes legitimately get none, are in [`docs/spec/tech/`](docs/spec/tech/).

```bash
vibe task start login-fix --repo api --repo web --brief "Fix the login redirect"
vibe task list
vibe task status login-fix
vibe task archive login-fix   # keep the spec files, remove the workspace
```

Workspaces live under `~/vibe-tasks`. `vibe task remove` refuses a workspace that is mid-flow and names every unsaved file before it deletes anything.

## Works with your agents

`vibe install` wires the hosts it finds and skips the rest with a note.

| Host | Wired by | Start the flow |
|---|---|---|
| **Claude Code** | embedded plugin, through `claude plugin` | `/flow` |
| **Codex** | embedded plugin, through `codex plugin`; trust its hooks once in `/hooks` | `$vibe` |
| **Factory Droid** | embedded plugin, through `droid plugin` | `/flow` |
| **OpenCode** | a `vibe.ts` hook shim that calls `vibe hook` | `/flow` |
| **Hermes** | configuration only: hooks and skills in `config.yaml` | skill invocation |
| **OMP** | a `vibe.ts` hook shim | skill invocation |

Any other agent that reads `AGENTS.md` still gets the rules as prose; it just does not get the hooks. `vibe doctor` reports each host's gaps as named findings, not failures.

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

### Homebrew — not on the tap yet

The formula is written, but `vibe-kit` has not been published to the tap, so this command does not work today:

```bash
brew install LennardZuendorf/tap/vibe-kit
```

Use the installer above until the formula lands.

### From source

```bash
git clone https://github.com/LennardZuendorf/vibe
cd vibe
cargo install --locked --path crates/vibe
vibe-spec --version      # confirms the compatibility name and the version
```

The bootstrapper can also build from source: `./install.sh --from-source`.

### Requirements

macOS or Linux, x86_64 or aarch64; Windows is not supported yet. `git` is needed for repository-scoped work. Building from source needs Rust 1.88.

## Development

```bash
cargo build -p vibe     # the single binary
bash tests/run.sh       # the full suite; must reach ALL SUITES PASSED
```

The suite covers the spec, flow, adapters, hook shims, engine, oracles, contracts, literal checks, skills, bootstrap, release and live `vibe-spec` checks. CI runs it on Linux and macOS, alongside `shellcheck`, strict spec validation and drift checks.

## Documentation

- [`spec/README.md`](spec/README.md) — the memory half, standalone.
- [`flow/README.md`](flow/README.md) — the flow half, standalone.
- [`docs/spec/product.md`](docs/spec/product.md) · [`tech.md`](docs/spec/tech.md) · [`plan.md`](docs/spec/plan.md) — vibe's own spec, kept as a working example.
- [`CHANGELOG.md`](CHANGELOG.md) — release notes.

## License

[MIT](LICENSE) © 2026 Lennard Zündorf
