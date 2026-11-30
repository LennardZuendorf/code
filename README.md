<div align="center">

<img src="docs/img/logo.png" alt="vibe" width="360">

**Spec-first structure for coding with agents.**

[![CI](https://github.com/LennardZuendorf/vibe/actions/workflows/ci.yml/badge.svg)](https://github.com/LennardZuendorf/vibe/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![built with](https://img.shields.io/badge/built%20with-rust%20%2B%20bash%20%2B%20markdown%20%2B%20node-informational)

</div>

---

**Durable specs, a flow with teeth, and budgeted instructions — three
binaries, no bundle.**

*Three tools, one language, no bundle.*

vibe is three small, independent tools for coding with agents: **spec**
(durable planning memory), **flow** (a state-machine workflow with real
teeth), and **instruct** (layered, budgeted instruction injection). Each
works alone; installed together they compose through file-based contracts,
never through code. One repo, one installer, three release trains.

|  | **spec** | **flow** | **instruct** |
|---|---|---|---|
| **What it is** | Durable `docs/spec/` planning layer — product / tech / design / plan / lessons — with templates and a validator. | State-machine workflow: routes each phase to the right skills, injects per-turn orders, guards its own write invariants with hooks. | ⏳ Planned — layered, budgeted instruction injection (global → repo → local → session tiers). |
| **Works with** | Any coding agent, or none. | Claude Code, OpenCode, and Factory Droid via `/flow`; Codex via skill invocation. Hooks are Claude Code-only. Other agents read the same rules as prose. | Claude Code + OpenCode, both ⏳ planned. |
| **Needs** | `bash` for installed skills/hooks; `vibe-spec` (dev build) for their validation. Source-built `vibe spec`/MCP needs no Node or peer binary; Git is required for global-first history and Git-aware code operations. | `bash`, plus Node ≥18 for today's engine — a static Rust binary in v0.4. | Nothing today (unbuilt) — a static Rust binary in v0.4. |
| **Install** | `./install.sh <repo> --only spec` | `./install.sh <repo> --only flow` | ⏳ planned: `./install.sh <repo> --only instruct` |
| **Deep dive** | [`spec/README.md`](spec/README.md) | [`flow/README.md`](flow/README.md) | [`docs/spec/tech/instruct.md`](docs/spec/tech/instruct.md) |

This repo builds itself with its own harness, so what you install is what is
dogfooded here.

For shared root instructions, MCP servers and skills across coding tools, see [Global store](#global-store).

## Shipped today (v0.3.x, plus the vibe-spec dev build)

Everything in this section is real, installable, and tested right now.
Commands are byte-exact — copy them as written.

### Install

**Prerequisites:** `bash` and `curl` (or `wget`), plus `git` for the target repo.
[`jq`](https://jqlang.github.io/jq/) and [Node](https://nodejs.org) ≥18 are
recommended — both halves degrade without them, but with no Node the flow's
hooks fall back to bash (guard, Stop gate) or go quiet. The `claude` CLI is needed only for the optional `--global --plugin` (and `--with-plugins`).

No clone required — run from inside the repo you want vibe in:

```bash
curl -fsSL https://raw.githubusercontent.com/LennardZuendorf/vibe/main/install.sh | bash
```

It fetches a snapshot (override with `VIBE_REF=<branch|tag>`) and installs
into the enclosing repo. Pass flags after `bash -s --`. Or, from a clone:

```bash
git clone https://github.com/LennardZuendorf/vibe.git && cd vibe
./install.sh <target-repo>
```

A bare run searches upward for the enclosing repo (a `docs/spec`/`.git` marker)
and, on a terminal, asks which mode you want.

**Where it installs.** Run from anywhere inside a repository or Git worktree —
the nearest repo/worktree root is the target, not the directory you ran from. A
plain directory with no Git ancestor uses the current directory.

| Mode | Command | What you get |
|---|---|---|
| **local** (default) | `./install.sh <repo>` | The full **stateful** kit at the resolved root: the `spec`, `using-spec` and `vibe` skills, the engine, and the native surface of every configured host. For Claude Code that is `/flow` plus the hooks wired via `.claude/settings.json`. |
| **global** | `./install.sh --global` | The **per-user skills**: `spec`, `using-spec` and `vibe` installed into each selected host's own user-level skills dir (Claude `~/.claude/skills`, Codex `~/.codex/skills`, Droid `~/.factory/skills`, OpenCode `~/.config/opencode/skills`) plus one shared `~/.agents/AGENTS.md` block. No host CLI needed, and re-running it changes nothing. It also reports the `vibe-spec` binary status (absent by default — see [The `vibe-spec` binary](#the-vibe-spec-binary)); `--build-spec-bin` builds and installs it. `--host <claude\|codex\|droid\|opencode\|all>` overrides detection; `--plugin` also installs the Claude plugin for its doctrine hook. |

```bash
./install.sh <repo> --only spec       # the spec framework alone
./install.sh <repo> --only flow       # the flow harness alone
./install.sh <repo> --adapters claude # symlink CLAUDE.md -> AGENTS.md (opt-in)
./install.sh <repo> --with-plugins    # also install companion plugins (superpowers)
./install.sh <repo> --dry-run         # print the plan, write nothing
```

**Host selection.** With no flag, the installer detects the `claude`,
`opencode`, `codex`, and `droid` CLIs on `PATH` and configures only the hosts it
finds. If it finds none, the host-neutral core still installs and the summary
prints the explicit selection syntax. `--platform LIST` overrides detection in
both directions — the listed hosts are configured whether or not their CLIs are
present:

```bash
./install.sh <repo> --platform claude,codex   # only these two hosts
./install.sh <repo> --platform none           # host-neutral files only
```

`--platform` takes a comma-separated list of `claude`, `opencode`, `codex`,
`droid`, or `none`; the **last** `--platform` flag wins, and `none` cannot be
combined with a host. What each host gets is in
[Platform support](#platform-support).

The repo is its own plugin marketplace, if you would rather skip the
installer:

```bash
claude plugin marketplace add LennardZuendorf/vibe
claude plugin install vibe@vibe
```

Uninstall removes only what the installer created — `docs/spec/**`, `AGENTS.md`
prose, unrelated hooks, and the flow cursor (unless `--yes`) survive:

```bash
./install.sh <repo> --uninstall             # cursor kept; --dry-run to preview
./install.sh <repo> --uninstall --yes       # also remove the flow cursor
./install.sh <repo> --uninstall --only flow # remove one half, leave the other
```

Every install records the artifacts it created in `.vibe/install-manifest.json`
(deliberately not gitignored), which is what makes re-install idempotent and
`--uninstall` safe: it removes only the recorded vibe-owned paths and preserves
user files in every shared directory. A repeat run leaves the managed files
byte-stable and keeps your live cursor and evidence receipts. `--uninstall`
inverts every host, regardless of `--platform`.

#### The `vibe-spec` binary

`/spec validate`, `vibe-spec root` and the spec hooks call the `vibe-spec`
binary. A plain install does **not** ship it (no release artifacts exist yet), so
`./install.sh --global` prints its status instead of pretending the skill set is
complete. Two ways to get it:

```bash
./install.sh --global --build-spec-bin      # build from this checkout, install to ~/.local/bin
cargo install --locked --path crates/vibe-spec   # from a clone
vibe-spec --version                              # confirm which binary you got
```

`--bin-dir DIR` puts it somewhere else; the installer prints a note when that
directory is not on PATH (it never edits a shell profile). Without the binary the
harness still runs: the `spec` skill reports the absence and falls back to the
bundled bash scripts, which validate a **flat legacy** root only. A layered
`docs/spec/` tree cannot be validated at all — the skill says so in its finish
line rather than claiming a pass. `doctor.sh` reports the same status as
`tool.vibe-spec`, and `install.sh` never fails because the binary is missing.

The current branch also builds the central `vibe` executable with spec operations
embedded. From a source checkout:

```bash
cargo install --locked --path crates/vibe
vibe spec --help
```

`vibe spec` runs without a peer `vibe-spec` or Node. This source build does not
change `install.sh` into a released-binary installer. Installed skills and spec
hooks still invoke the compatibility `vibe-spec`; keep it available for them.
Project storage and local MCP are implemented on this branch; shipping remains
gated. See the [spec guide](spec/README.md) for context, revisions and reconciliation.

### spec — the planning layer

The spec holds current project decisions: what you are building, why, and how.
Choose its storage mode when registering the project:

- **Repo-first:** durable specs and feature designs/plans live in the code
  repository. Operations follow the selected or matching ambient checkout. Outside
  the selected project, project-only access uses the registered main checkout's
  actual branch, whatever that branch is named.
- **Global-first:** the complete durable spec and feature designs/plans live
  outside code repositories. Clones/worktrees of the same project and stored
  branch share that spec; different branches evolve separately.

This repository keeps its canonical tree at `docs/spec/`. Its durable layer has
the four hubs (`product.md`, `tech.md`, `design.md`, `plan.md`), `lessons.md` and
linked typed notes. Default feature designs/plans use `docs/superpowers/`; the
`<root>/features/<name>/` layout is the fallback described in the spec guide.
Root docs carry no backlog. Feature wrap-up promotes durable decisions and
removes temporary feature artifacts through the approved lifecycle.

```bash
# Run in the intended code checkout; choose one mode for that project.
vibe spec project init --mode repo-first
# Or, for a project without existing repository specs:
vibe spec project init --mode global-first
vibe spec context
```

Project registration selects storage; `vibe spec setup` installs optional hooks
and router files, and `vibe spec init` seeds documents. These are separate steps.
Use an explicit registered ID to launch the local server:

```bash
vibe spec --project "$PROJECT" mcp --stdio
```

Set `PROJECT` to the ID returned by project init or `vibe spec project list`. The server
uses local stdio. It does not install harness configuration or provide remote sync.

```bash
/spec setup            # choose and seed the spec root
/spec strategy         # write root product/tech/design/plan
/spec feature <name>   # scope and design a named feature
/spec validate         # check structural consistency
```

The `/spec` skill is Markdown and bash. Validation (`/spec validate`) runs the
`vibe-spec` binary, which is a Rust dev build today (see [Install](#install)).

### flow — the workflow harness

Everything starts at `idle`. The cursor `.agents/skills/vibe/state.json` —
`{flow, phase, feature}` — points at one of 13 states in `state-machine.json`,
the source of truth for each state's skill, delegates, write surface, and
legal `next`.

```bash
/flow feature.design my-feature   # start a feature; names the feature
/flow feature.plan                # advance to planning
/flow idle                        # abort — always legal
```

Most edges auto-advance; `feature.plan → feature.impl` and `feature.verify →
feature.compound` are **gated** and need an explicit confirm token.

| Hook | Does | Without Node |
|---|---|---|
| `SessionStart` | Re-injects the working-model doctrine each session (and on `compact`). | quiet |
| `UserPromptSubmit` | Every turn, two byte-stable lines naming the state and its transition command; full orders on the turn after the cursor moves. | quiet |
| `PreToolUse` | Guards the write invariants on file-tool calls (Edit/Write/MultiEdit/NotebookEdit/Bash); on `Bash` it only warns. | **still blocks**, via `flow/hooks-fallback/` |
| `Stop` | Warn-first exit checks; blocks in `*.verify` without a fresh evidence receipt. | **still blocks**, via `flow/hooks-fallback/` |

The flow runs on a zero-dependency Node engine ([`flow/engine/`](flow/engine/)).
In an installed repo it is `node .agents/skills/vibe/engine/cli.mjs <command>`
— shortened to `vibe` below:

Orders arrive once, on the turn after the cursor moves. If they are lost (a
compaction, a missed turn), `vibe orders` or `bash .agents/skills/vibe/scripts/orders.sh`
recovers them.

```bash
vibe state get | vibe state set <target>   # read / move the cursor
vibe orders                                # the current state's orders
node .agents/skills/vibe/engine/cli.mjs doctor # Flow install health report (warn-only, always exits 0)
vibe render --list                         # what each injection channel composes, and from where
vibe policy decide <path>                  # the write-invariant verdict for a path
```

A root `vibe.json` (never rewritten by install) turns injected content
blocks on or off and adds your own — see [`flow/README.md` § Injection
config](flow/README.md#injection-config-vibejson). Flow also *delegates* to
external skills declared in [`flow/reference/deps.json`](flow/reference/deps.json)
(superpowers, feature-dev, reported by the Flow doctor); a missing one degrades,
never hard-fails.

### Today's layout

```text
your-repo/                     # after install
├── .agents/skills/
│   ├── spec/                  # the spec framework
│   ├── using-spec/            # session router; sibling of spec
│   └── vibe/                  # the flow: router, phase files, state machine, engine
├── .claude/                   # Claude adapter: /flow + hooks + settings.json
├── .opencode/                 # OpenCode: /flow project command
├── plugins/vibe/              # Codex: skill package (+ .agents/plugins/marketplace.json)
├── factory-plugin/            # Factory Droid: /flow + skills (+ .factory-plugin/marketplace.json)
├── .vibe/install-manifest.json # what this install created; --uninstall reads it
├── docs/spec/                 # your durable project memory
└── AGENTS.md                  # merged instructions (CLAUDE.md may symlink here)
```

Each host surface appears only when that host was configured — a Claude-only
install writes `.claude/` and nothing under `.opencode/`, `plugins/`, or
`factory-plugin/`. In **this** repo the canonical halves live at
[`spec/`](spec/) and [`flow/`](flow/); `.agents/skills/{spec,using-spec,vibe}` are
compatibility symlinks (three sibling skill dirs, `using-spec` never nested).

## Tests

```bash
bash tests/run.sh   # spec + flow + adapters + engine suites
```

CI runs `shellcheck` on every tracked `*.sh`, the combined suite on Linux and
macOS `bash` 3.2, the engine suite jq-less and from a space-containing path, a
`CLAUDE_PROJECT_DIR` hermeticity leg, `vibe-spec validate --strict`,
`vibe-spec check-drift`, and `vibe-spec migrate --to docs/spec --check`.

## v0.4 target

The re-architecture is in progress. The spec commands and central embedded spec
entry described above are implemented in source; release/install work remains
gated. Flow, Instruct and general Spaces commands below retain their stated
planned status. Skills and spec hooks still call the compatibility `vibe-spec`.
Detail lives in
[`docs/spec/tech.md`](docs/spec/tech.md) and its branch docs, including
[`docs/spec/tech/instruct.md`](docs/spec/tech/instruct.md) for the instruct tool.

### Three binaries, one contract layer

`vibe-spec`, `vibe-flow`, `vibe-instruct` are independent tool entry points.
Cross-tool traffic uses file contracts and optional peer execution. The sole
approved tool-crate import is central `vibe -> vibe-spec`, which embeds the shared
spec application layer. The spec-only MCP adapter admits its reviewed rmcp/Tokio
dependency closure; this does not enable async/network dependencies in other
tools or core. `contracts/` holds versioned schemas and golden fixtures;
changes remain additive within a major and readers ignore unknown fields.

### `.vibe/` — the per-repo vibe directory (⏳ planned)

```text
.vibe/
├── spec.json, flow.json, instruct.json   # per-tool config; each tool reads only its own file
├── blocks/*.md                           # repo-shared instruction blocks
├── providers/*.json                      # provider manifests
├── local/                                # personal, git-excluded (.git/info/exclude)
└── run/                                  # runtime, gitignored
    ├── flow/state.json, ledger.jsonl, evidence/
    ├── inject/<provider>.json
    ├── instruct/sessions/<id>.json
    └── agents-md/<NN>-<owner>.md
```

The cursor moves from `.agents/skills/vibe/state.json` to
`.vibe/run/flow/state.json` (`vibe-flow migrate`).

### spec root moves to `docs/spec/`

Default `docs/spec/`, legacy `.spec/` still resolved. `vibe-spec migrate --to docs/spec` <!-- literal -->
rewrites this repo in one commit. spec also adopts **OpenSpec
grammar** (`### Requirement: <ID>`, `#### Scenario:` GIVEN/WHEN/THEN,
`## ADDED|MODIFIED|REMOVED Requirements`) inside vibe's own document model —
grammar-compatible, not layout-adoption — plus `vibe-spec export|import --openspec <dir>` (dev build only; not yet wired into skills or CI scripts).

### flow TUI

`vibe-flow tui` (ratatui): a live pane (cursor, legal next, orders, ledger
tail), transitions with the same teeth as `state set`, and workflow
recording (`r`/`n`/`s`) to `~/.config/vibe/flows/<name>.json`.

### Installer (planned interface)

```bash
# ⏳ planned — not runnable today
./install.sh --only spec,flow,instruct --platform claude,opencode,none --dry-run
./install.sh --uninstall
```

`install.sh` becomes a POSIX-sh `curl | sh` bootstrapper: detect the target
triple, fetch prebuilt binaries from GitHub Releases, verify checksums, fall
back to `cargo install --locked`, and register each platform's plugins.
`~/.vibe/installed.json` records actions so `--uninstall` reverses only that.

### Degrade matrix

Any subset can be installed; each still does something useful alone.

| Installed | You get |
|---|---|
| spec only | docs, validate, agents, block, pre-commit; no cursor, no injection |
| flow only | full machine, guard, tooth, TUI; adherence via block only; orders cite spec paths if the dir exists, no lessons |
| instruct only | tiers, rules block, its own injection; no providers → only rules |
| spec + flow | orders carry lessons-by-tag and plan rows; delegates resolve; no injection |
| flow + instruct | state line, edge orders, guard events injected; no spec content |
| spec + instruct | blocks composed; spec drift events injected |
| all three | today's behaviour, decoupled |

### Target repo layout

```text
vibe/
├── crates/{vibe-core,vibe-spec,vibe-flow,vibe-instruct,vibe-signals,vibe-parity}/
├── spec/        # plugin: .claude-plugin/ skills/spec/ commands/ agents/ hooks/ bin/ opencode/ reference/ README.md
├── flow/        # plugin: … + state-machine.json policy.json bin/fallback/
├── instruct/    # plugin: … + blocks/ (shipped defaults)
├── contracts/   # schemas + goldens + run.sh
├── oracles/{js,bash}/ + MANIFEST.sha256
├── tests/parity/ (corpus, GREEN.hard)   tests/run.sh
├── .claude-plugin/marketplace.json
├── install.sh
├── .vibe/       # this repo's own config + blocks (+ run/, local/ ignored)
├── docs/spec/   # this repo's memory
└── .agents/skills/{spec,flow,instruct} → ../../<tool>/skills/<tool>  (compat)
```

## Roadmap

Five phases, each a binary gate. Parallel tracks open once
foundations land: flow (F5→F10), instruct (F11→F15), spec (F16→F20).

| Phase | Focus | Features |
|---:|---|---|
| 0 | Foundations — contracts, workspace core, oracle parity harness | F1–F4 |
| 1 | flow — cursor, teeth hooks, machine-teeth, orders/payload, signals, TUI | F5–F10 |
| 2 | instruct — tiers/blocks, providers, sources/sync, adapters, migration | F11–F15 |
| 3 | spec — root discovery, validators, delta engine, hooks/agents, migrate | F16–F20 |
| 4 | Distribution + retirement — packaging, release, legacy removal, doc truth | F21–F24 |

F1 (the spec path-resolution hotfix) is a same-week fix on the current bash
tree, ahead of the phases above. Full sequence and evidence criteria:
[`docs/spec/plan.md`](docs/spec/plan.md). The per-feature issue drafts are under
[`docs/roadmap/`](docs/roadmap/).

## Platform support

One project install lays down a host-neutral core plus a native surface for each
configured host. Paths below are relative to the installed root.

| Host | Start the flow workflow | Skills live at | Wired per host |
|---|---|---|---|
| **Claude Code** | `/flow` — native project command (`.claude/commands/flow.md`) | `.agents/skills/{spec,using-spec,vibe}` + `.claude/skills/{spec,using-spec,vibe}` | All hooks, via `.claude/settings.json`. |
| **OpenCode** | `/flow` — native project command (`.opencode/commands/flow.md`) | `.agents/skills/{spec,using-spec,vibe}` | No hook integration. |
| **Codex** | Skill invocation only — `$vibe` (or the skill picker `/skills`); there is no synthetic `/flow` command | `.agents/skills/{spec,using-spec,vibe}` + `plugins/vibe/skills` | No hook integration; no native agent registration. |
| **Factory Droid** | `/flow` — native project command (`factory-plugin/commands/flow.md`) | `.agents/skills/{spec,using-spec,vibe}` + `factory-plugin/skills` | No hook integration; no native droid registration. |
| **Other `AGENTS.md` readers** | Manual — the agent follows the `AGENTS.md` rules as prose | `.agents/skills/{spec,using-spec,vibe}` (plain files) | No hooks, no native command. |
| **Bare git / any editor** | — (spec framework only) | — | `docs/spec/` docs, templates, `vibe-spec`. |

The **spec** workflow is skill-invoked on every host (the skill is
user-invocable, so hosts that list skills as commands offer it as `/spec`). Hooks are **Claude Code-only** in this slice: OpenCode, Codex,
and Factory Droid get skills and a workflow entry point, not per-turn inject,
guard, or stop-gate wiring — and no host gets native agent/droid registration.
(The `vibe` store hook below is separate and covers all four harnesses.)
The install summary reports a host's hooks only when their wiring actually
installed. Budgeted instruction injection (`instruct`) remains ⏳ planned.

## Global store

`vibe` (crate `crates/vibe`) keeps one user-level store and projects it into Claude Code, Codex, OpenCode and Factory droid. Decision: [D48](docs/spec/decisions/d48-global-store-and-projection.md); tech note: [`cli-store.md`](docs/spec/tech/cli/cli-store.md).

**Shared configuration:** edit one source, then run `vibe config sync` to update the configured tools.

| Shared item | Source | How tools receive it |
|---|---|---|
| Root instructions | `AGENTS.md` in the store | Claude imports it; Codex and Droid receive managed copies; OpenCode reads it through the Vibe plugin. |
| MCP servers | `mcp.json` in the store | Vibe translates each definition into the tool's native configuration or OpenCode plugin. |
| Skills | Store `skills/` plus `store.json` → `skills.sources` | Links in `~/.claude/skills` and the shared `~/.agents/skills`; existing user-owned skills are preserved. |

Servers are shared across all enabled tools by default. Add `"harnesses": ["claude", "codex"]` inside a server definition to limit it; valid IDs also include `opencode` and `droid`.
Extra native MCP servers can coexist with Vibe. A same-named native server that Vibe does not own takes precedence; Vibe preserves it instead of taking it over.

After [building the central executable](#the-vibe-spec-binary), run `vibe config install --toolkit "$PWD/.agents/skills"` from this checkout to register Vibe's `spec`, `using-spec` and `vibe` skills and wire detected tools.
Custom skill sources are directories containing child folders with `SKILL.md`. The store's `skills/` wins over extra sources; extra sources are searched in order.

This is local, one-way configuration sharing, not cloud/device sync or reverse-import of tool edits. It links skills and installs Vibe's OpenCode adapter; it does not install arbitrary marketplace plugins, synchronize every native setting, or replace project-level framework setup through `install.sh`.

```bash
vibe config install [--harness claude,codex] [--dry-run]   # store init, one SessionStart hook per detected harness, OpenCode plugin, then sync
vibe config import-mcp ~/old/mcp.json                # merge servers; secrets become ${VIBE_<SERVER>_<FIELD>}
vibe config sync [--dry-run] [--json]                      # full projection, including Claude MCP via `claude mcp add-json`
vibe config status                                   # per-harness drift, skips, conflicts
vibe config uninstall [--dry-run]                          # reverse exactly what vibe created; the store stays
```

**Breaking change:** Old invocations fail. Update external scripts to use these commands:

| Old command | Replacement |
|---|---|
| `vibe store init` | `vibe config init` |
| `vibe store import-mcp` | `vibe config import-mcp` |
| `vibe store status` | `vibe config status` |
| `vibe sync` | `vibe config sync` |
| `vibe install` | `vibe config install` |
| `vibe uninstall` | `vibe config uninstall` |
| `vibe doctor` | `vibe config doctor` |

Store layout (`~/.config/vibe/`):

```text
store.json   # harness switches, extra skill sources
AGENTS.md    # root instructions, the single source
mcp.json     # {"mcpServers":{...}}
skills/      # one dir per skill, each with SKILL.md
```

`install` wires the harnesses it detects (configuration directory present, or its CLI `claude`, `codex`, `opencode`, `droid` on `PATH`); an undetected one gets a note, and `--harness <id>` forces it. Without the `claude` CLI, `install` and `sync` skip the Claude MCP step with one note and exit 0; after you install the CLI, run `vibe config sync` once to project MCP.

After install, each harness session-start hook checks for store changes and re-projects when needed; an unchanged store can skip this work, so use `vibe config sync` to check target-only drift. When something changed, the hook prints one notice line: a `{"systemMessage":"vibe: …"}` JSON line for Claude, Codex and Factory (shown to you), plain text for OpenCode. The hook never injects instruction content and always exits 0. Claude MCP changes need `vibe config sync`; until you run it, every session start repeats the notice, and `vibe config status` shows `claude mcp: out of date`. vibe changes only its own marker blocks and the entries it recorded in `state.json`; everything else survives install, sync and uninstall.

**Secrets.** vibe never writes a secret it detects on import. Keep API keys in your environment and reference them as `${NAME}` placeholders in `mcp.json`; `vibe config import-mcp` does the replacement and prints variable names only (`--keep-literals` opts out). An env secret of a valid key `K` becomes `${K}` only when the name is unreserved in the store/input and earlier allocations; otherwise it gets a collision-free `${VIBE_<SERVER>_<FIELD>}` name. Credentials remain independently named across servers, even when their literal values match. Codex stdio cannot rename env variables: import warns and Codex skips an applicable server whose placeholder name differs from its env key. Headers and URLs get server-qualified names. Literals you write into `mcp.json` yourself are projected as written, with a `literal secret-looking value projected` note. URL userinfo is never rewritten and always warns.

Projection allows intentionally linked configuration roots and internal directory links. It refuses symlinked target files and descendant paths that escape the resolved root or cross dangling links. Linked read-only store inputs remain supported.

A heartbeat keeps the exclusive projection lock fresh during CLI work. Age alone does not prove its holder stopped. If a crash leaves a lock, `vibe config doctor` identifies it; independently verify the holder stopped, then remove that exact lock file and retry. The same holds for the task workspace locks in the store (`workspaces.lock`, `workspace-<id>.lock`): a killed `vibe task` run leaves them, and `vibe config doctor` lists each one with its age.

| Variable | Effect |
|---|---|
| `VIBE_STORE` | the whole global root (default `~/.config/vibe`): the store files and what later CLI slices keep beside them |
| `VIBE_STATE` | state dir (default `~/.local/state/vibe`) |
| `VIBE_TOOLKIT` | directory holding vibe's own skills, added as a skill source by `install` |
| `VIBE_SPEC_BIN` | deprecated and ignored; `vibe spec` runs inside `vibe` |

Known limits: Windows skills links are skipped; a Codex `config.toml` with a root inline `mcp_servers = {…}` gets no vibe MCP block.

## Task workspaces

`vibe task` gives one task its own folder: one git worktree per repository (all on one branch), a task-level `AGENTS.md` that carries your global lessons, a spec folder outside every repository and a single flow cursor. Repositories must be registered first (`vibe spec project init`). Workspaces live under `~/vibe-tasks` (`VIBE_WORKSPACES` overrides).

```bash
vibe task start login-fix --repo api --repo web \
  --brief "Fix the login redirect"          # worktrees, AGENTS.md, flow seeded at feature.design
vibe task start login-fix --repo api --repo web   # re-run: finish an interrupted start (idempotent)
vibe task list [--json]                     # id, state, flow phase, uncommitted files, stale flag
vibe task status [login-fix] [--json]       # per-repo branch, ahead/behind, last ledger transitions
vibe task archive login-fix                 # move uncommitted/ignored spec files to docs/spec/archive/<id>/, then remove
vibe task remove login-fix                  # remove the workspace; the branch stays
```

`start` takes `--from BASE` (the ref each new branch is cut from), `--branch B` (default `task/<id>`) and `--brief-file FILE` (instead of `--brief`). Without a brief the workspace stays idle. After `start`, run `cd <workspace> && claude`.

`remove` and `archive` refuse only a workspace that is mid-flow (finish with compound, or `vibe flow --root <path> state set idle`). Uncommitted and git-ignored files do not block them: both commands name every such path in a `warn:` block first (a wholly ignored folder such as `target/` or `node_modules/` is one `name/` line; spec files stay one line each), and `archive` is how to keep task spec files. They also refuse a registry entry or folder that is not what `start` made, and they never follow a symlink.

`vibe flow …` passes its arguments through to the flow tool (`vibe flow state get`, `vibe flow --root <path> state set idle`), as `vibe spec …` does for the spec tool.

## Documentation

- [`spec/README.md`](spec/README.md) · [`flow/README.md`](flow/README.md) — each half, standalone.
- [`docs/spec/product.md`](docs/spec/product.md) · [`docs/spec/tech.md`](docs/spec/tech.md) · [`docs/spec/plan.md`](docs/spec/plan.md) — the harness's own specs, a living worked example.
- [`CHANGELOG.md`](CHANGELOG.md) — release notes.

## License

[MIT](LICENSE) © 2026 Lennard Zündorf
