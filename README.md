<div align="center">

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/img/banner-still.png">
  <img src="docs/img/banner.gif" alt="Vibe Kit: vibe coding, with a spine." width="100%">
</picture>

[![status](https://img.shields.io/badge/status-v0.4.0-D4FF00?style=flat&labelColor=0A0A0C&color=D4FF00)](CHANGELOG.md)
[![license](https://img.shields.io/badge/license-MIT-D4FF00?style=flat&labelColor=0A0A0C&color=D4FF00)](LICENSE)
[![built with](https://img.shields.io/badge/built%20with-rust-D4FF00?style=flat&labelColor=0A0A0C&color=D4FF00)](#install)
[![hosts](https://img.shields.io/badge/hosts-6-D4FF00?style=flat&labelColor=0A0A0C&color=D4FF00)](#hosts)

**Vibe coding, with a spine.** Specs that outlive the chat, gated phases that stop agents from coding before there's a plan, and one config store for every agent you use. One Rust binary. Works with Claude Code, Codex, Droid, OpenCode, Hermes and OMP.

[Install](#install) · [Quickstart](#quickstart) · [How it works](#how-it-works) · [Hosts](#hosts) · [Roadmap](#roadmap)

</div>

---

## Why

| Without it | With Vibe Kit |
|---|---|
| Agent forgets the plan between sessions | The plan lives in `docs/spec/` and loads every session |
| Agent writes code before anyone agreed what to build | Gated phases: no `feature.impl` until the plan is confirmed |
| Every tool wants its own rules file, MCP list and skills folder | One store in `~/.config/vibe`, synced to each host |

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/LennardZuendorf/vibe/v0.4.0/install.sh | sh
vibe install
```

`install.sh` downloads the tarball for your platform, checks it against `SHA256SUMS` and installs `vibe` into `~/.local/bin`. It never edits agent configuration; `vibe install` does the wiring. macOS and Linux, x86_64 and aarch64. On Homebrew: `brew install LennardZuendorf/tap/vibe-kit`, then `vibe install`.

From source (Rust 1.88):

```bash
git clone https://github.com/LennardZuendorf/vibe
cd vibe
cargo install --locked --path crates/vibe
vibe install
```

## Quickstart

```text
vibe install --local                   # 1. wire this repo
/spec setup                            # 2. in your agent: write the hubs
/flow feature.design my-feature        # 3. start a gated feature
```

`vibe doctor` shows what is connected and what is missing. `vibe flow status` shows where the work stands.

## How it works

The flow is a state machine. Most edges advance on their own; `⇒` marks a gate that waits for your explicit confirm.

```text
idle → feature.design → feature.plan ⇒ feature.impl → feature.verify ⇒ feature.compound → idle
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
| spec | Project memory in `docs/spec/`: hubs, lessons, strict validation, MCP server | shipped |
| flow | Phases, gates, per-turn orders and write policy enforced by hooks | shipped |
| config | One store of instructions, MCP servers and skills, projected into every host | shipped |
| task | One worktree per feature, one branch, one flow cursor | shipped |
| steering | Budgeted instruction tiers: the right rule, at the right turn | [ PLANNED ] |

Six skills ship with the binary — `vibe` at the root, then `vibe:spec`, `vibe:flow`, `vibe:review`, `vibe:task` and `vibe:config`.

The full command guide is in [docs/cli.md](docs/cli.md).

## Hosts

`vibe install` wires the hosts it finds and skips the rest with a note.

| Host | How Vibe Kit plugs in |
|---|---|
| Claude Code | Embedded plugin, installed through `claude plugin`. Start the flow with `/flow`. |
| Codex | Embedded plugin, installed through `codex plugin`; trust its hooks once in `/hooks`. Start with `$vibe`. |
| Factory Droid | Embedded plugin, installed through `droid plugin`. Start with `/flow`. |
| OpenCode | A `vibe.ts` hook shim that calls `vibe hook`. Start with `/flow`. |
| Hermes | Configuration only: hooks and skills in `config.yaml`. Start by invoking the skill. |
| OMP | A `vibe.ts` hook shim. Start by invoking the skill. |

Any other agent that reads `AGENTS.md` still gets the rules as prose, without the hooks.

## Roadmap

Phases 0–4 and the v0.5 CLI front door are tracked in [docs/roadmap](docs/roadmap/README.md); release notes are in the [changelog](CHANGELOG.md).

## License

[MIT](LICENSE) © 2026 Lennard Zündorf
