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

`install.sh` downloads the tarball for your platform, checks it against `SHA256SUMS` and installs `vibe` into `~/.local/bin`. It never edits agent configuration; `vibe install` does the wiring. macOS and Linux, x86_64 and aarch64. A Homebrew formula is written but not on the tap yet.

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

| Part | What it does | Status |
|---|---|---|
| spec | Project memory in `docs/spec/`: hubs, lessons, strict validation, MCP server | shipped |
| flow | Phases, gates, per-turn orders and write policy enforced by hooks | shipped |
| config | One store of instructions, MCP servers and skills, projected into every host | shipped |
| task | One worktree per feature, one branch, one flow cursor | shipped |
| steering | Budgeted instruction tiers: the right rule, at the right turn | [ PLANNED ] |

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
