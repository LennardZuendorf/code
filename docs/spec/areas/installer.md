---
type: area
code:
  - "install.sh"
  - "scripts/package-release.sh"
  - "crates/vibe/src/cmd/install.rs"
  - "crates/vibe/src/payload.rs"
  - "crates/vibe/build.rs"
updated: 2026-12-04
---

# Installer

## Product piece

| Piece | What It Owns | Lives In |
|---|---|---|
| bootstrapper | Installs the prebuilt `vibe` binary only | `install.sh` |
| `vibe install`, `uninstall`, `doctor` | Wires, reverses, checks six hosts | `crates/vibe/src/cmd/` |
| release | One tag, four tarballs, `SHA256SUMS` | [CI](../tech/rust/rust-distribution-ci.md) |

## Bootstrapper

`curl -fsSL …/install.sh | sh -s -- [--version V] [--bin-dir D] [--from-source]`.
POSIX `sh`; macOS and Linux (`x86_64`, `aarch64`; Linux is musl). It fetches
`vibe-<ver>-<triple>.tar.gz` and `SHA256SUMS`, refuses on a checksum mismatch and
installs `vibe` into `~/.local/bin`. It never runs the binary or configures an agent.
Re-running it upgrades the binary. `--from-source` builds with cargo.

## `vibe install`

`vibe install [--claude --codex --droid --opencode --hermes --omp | --all]
[--global | --local [DIR]] [--dry-run]`. No host flag selects detected hosts. A
detected host without its CLI is skipped with a note; a flagged one is an error.
Re-install is idempotent and refreshes payloads (the upgrade step).

| Host | Plugin path | Hooks |
|---|---|---|
| Claude, Droid | `plugin marketplace add` + `plugin install`, user or project scope | plugin `hooks.json` |
| Codex | user-scope plugin; `--local` adds a marked block in `.codex/config.toml` | plugin manifest, `/hooks` trust once |
| OpenCode | file write: `~/.config/opencode/plugins/vibe.ts` or `<repo>/.opencode/plugins/vibe.ts` | TS shim |
| OMP | `omp plugin` marketplace + install, user or project scope | TS shim |
| Hermes | no plugin: marked blocks in `~/.hermes/config.yaml`; `--local` falls back to it | shell hooks |

Plugins come from a local marketplace under `<data>/plugins/<version>/`, rendered from
payloads embedded in the binary (`build.rs` allowlist; no checkout needed). Hook
commands are the absolute `vibe` path plus `hook <event> --host <id>`.
`--local` also ensures the global store, then inits the repo: `AGENTS.md` block, flow
cursor, `.gitignore` lines; `vibe spec init` is only a printed Note. `vibe-spec` and
`vibe-flow` multicall links are created beside the binary.

Lifecycle (records, uninstall, migration, embedded data, doctor, Claude Code on the web): [installer-lifecycle.md](installer-lifecycle.md).
