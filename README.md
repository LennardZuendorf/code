<div align="center">

<img src="docs/img/logo.png" alt="Vibe Kit" width="360">

**Vibe Kit — spec-first structure for coding with agents.**

*The product is Vibe Kit. The command is `vibe`.*

[![CI](https://github.com/LennardZuendorf/vibe/actions/workflows/ci.yml/badge.svg)](https://github.com/LennardZuendorf/vibe/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![built with](https://img.shields.io/badge/built%20with-rust%20%2B%20bash%20%2B%20markdown%20%2B%20node-informational)

</div>

---

**Durable specs, a flow with teeth, and budgeted instructions — one product,
one orchestrator.**

*One product, four concerns, one binary.*

vibe is one product for coding with agents. Four concerns live inside it, kept
apart by narrow interfaces rather than by install boundaries (D52): **memory**
(the durable `docs/spec/` planning layer), **flow** (a state machine with real
teeth), **steering** (layered, budgeted instruction injection) and **tasks**
(feature worktrees and the cursors that survive interruption). One binary,
`vibe`, dispatches all four — `vibe spec`, `vibe flow`, `vibe task`, `vibe hook`,
`vibe install`, `vibe doctor`, `vibe status`, `vibe sync`, `vibe uninstall`.

|  | **memory** | **flow** | **steering** | **tasks** |
|---|---|---|---|---|
| **What it is** | Durable `docs/spec/` planning layer — product / tech / design / plan / lessons — with templates and a validator. | State-machine workflow: routes each phase to the right skills, injects per-turn orders, guards its own write invariants with hooks. | ⏳ Planned — layered, budgeted instruction injection (global → repo → local → session tiers). | ⏳ Planned — one worktree per member repo per feature, one flow cursor per worktree. |
| **Works with** | Any coding agent, or none. | Claude Code, Codex, Factory Droid, OpenCode, Hermes and OMP, each with hooks through `vibe hook`. Other agents read the same rules as prose. | Claude Code + OpenCode, both ⏳ planned. | Any agent; Git is the substrate. |
| **Install** | one binary, `vibe install` | same binary, same command | same binary | same binary |

This repo builds itself with the same spec and flow, but still runs the legacy bash/Node hook adapters (frozen-oracle twins, see `AGENTS.md`); installs elsewhere use the `vibe hook` plugin path.

For shared root instructions, MCP servers and skills across coding tools, see [Global store](#global-store).

## Shipped and working today

Everything in this section is tested on `main` right now. One line in it is not
yet true for a stranger — **there is no published release** — and that line says
so where it appears, rather than at the bottom of the section.

### Install

No release has been published yet: `releases/latest/download/SHA256SUMS` returns
404, so the one-line bootstrapper has nothing to download. **Build from source
today:**

```bash
git clone https://github.com/LennardZuendorf/vibe && cd vibe
./install.sh --from-source     # cargo build, then `vibe` into ~/.local/bin
vibe install                   # global scope: every detected agent
```

`install.sh` is a POSIX `sh` bootstrapper. With `--from-source` it builds the
workspace and installs `vibe`, and links `vibe-spec` and `vibe-flow` beside it as
compat symlinks to the same binary. Without it, it expects a release tarball for
your platform (macOS or Linux, x86_64 or aarch64), checks it against
`SHA256SUMS`, and installs the same way — that path starts working the day
`release.yml` publishes its first tag.

Once a release exists, the two-line install becomes:

```bash
curl -fsSL https://raw.githubusercontent.com/LennardZuendorf/vibe/main/install.sh | sh
vibe install            # global scope: every detected agent
```

The first release is `v0.4.0`; an `-rc` tag proves the pipeline first.

**Prerequisites:** `cargo` for `--from-source`; `curl` (or `wget`) and
`sha256sum`/`shasum` for the release path; the CLI of each agent you want wired
(`claude`, `codex`, `droid`, `opencode`, `hermes`, `omp`). `git` is needed for
repository-scoped work.

Bootstrapper flags (after `sh -s --` when piped): `--version X.Y.Z` pins a release
(`0.4.0-rc.1` style tags work only this way), `--bin-dir DIR` changes the target,
`--from-source` builds with `cargo install --locked --git` (the default branch, or tag `v<ver>` with `--version`) when no artifact matches your platform or `SHA256SUMS` cannot be fetched; without the flag the script stops with a hint to rerun it.

**Hosts and scope.** `vibe install` takes host flags and a scope:

```bash
vibe install                          # every detected agent (CLI on PATH or config dir present), global scope
vibe install --claude --codex         # only these; a named host without its CLI is an error
vibe install --all                    # every host; a host without its CLI is a skip note
vibe install --local                  # this repository: project config, AGENTS.md block, flow cursor
vibe install --local --opencode       # scope and hosts combine
vibe install --global --dry-run       # print the plan, write nothing
```

Host flags: `--claude --codex --droid --opencode --hermes --omp`. With no flag, `vibe install`
selects every agent whose CLI is on `PATH` or whose config directory exists, and skips with a
note any of those without a CLI. `--all` selects all six hosts but is not "explicit" like the
named flags: a host without its CLI is a skip note, not an error. `--all` cannot be combined with host flags. `--local`
writes the agent's normal project config (absolute paths are fine; vibe is
single-user tooling) and never touches `docs/spec/` or an existing flow cursor.

What each host gets:

| Host | Mechanism |
|---|---|
| Claude Code | the embedded plugin, installed through `claude plugin`; the plugin carries the hooks and the `spec`, `using-spec` and `vibe` skills |
| Codex | the embedded plugin through `codex plugin`; hooks inline in the manifest (trust them once in `/hooks`) |
| Factory Droid | the embedded plugin through `droid plugin` |
| OpenCode, OMP | a `vibe.ts` hook shim that calls `vibe hook` |
| Hermes | config-only: hooks and skills in `config.yaml` |

Choose one scope per host: Droid refuses a project install of a plugin already installed at user scope, so run `vibe uninstall --droid` before `vibe install --droid --local` (or the reverse). Codex has no project scope: `vibe install --codex --local` installs the plugin at user scope and writes only the project config block, so `vibe uninstall --codex --local` removes the block and leaves the plugin; run `vibe uninstall --codex` to remove it.

Every hook is `"<absolute vibe path>" hook <event> --host <id>`; rerun `vibe install`
after moving the binary. `vibe doctor [hosts] [--local]` checks the wiring and names
known gaps (for example OpenCode cannot force a Stop continue); it compares the hook
binary's major.minor with the running `vibe`.

**Uninstall** reverses only what was recorded, and refuses to claim a clean restore
from an empty record list:

```bash
vibe uninstall [hosts] [--global|--local [DIR]] [--dry-run]
```

The global store (`~/.config/vibe`) stays; the `vibe-spec` / `vibe-flow` links made
by `install.sh` are removed by hand if you want them gone.

**Migrating a repository from the old installer (< 0.4).** `vibe install --local` on a
repo with a legacy `.vibe/install-manifest.json` removes the wiring that manifest
owns (the `.claude/hooks/*` scripts, their `settings.json` entries and the copied
`.agents/skills/*`) and installs the new way. The flow cursor and `docs/spec/` are
never touched. The old `./install.sh <repo> [--only|--platform|--uninstall]` flags are gone.
Flow data left in the repo (`.agents/skills/vibe` or `.agents/flow`) overrides the data embedded in the binary, so a stale copy keeps old policy: `vibe doctor --local` warns about it; delete the directory to use the binary's data.

From a clone, for development:

```bash
cargo install --locked --path crates/vibe   # the same binary
vibe spec --help
```

The `/spec validate` command runs `vibe-spec` (the multicall link to `vibe`);
`vibe-spec --version` confirms which binary you got. See the
[spec guide](spec/README.md) for context, revisions and reconciliation.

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

| Hook | Does |
|---|---|
| `SessionStart` | Re-injects the working-model doctrine each session (and on `compact`). |
| `UserPromptSubmit` | Every turn, two byte-stable lines naming the state and its transition command; full orders on the turn after the cursor moves. |
| `PreToolUse` | Guards the write invariants on file-tool calls (Edit/Write/MultiEdit/NotebookEdit/Bash); on `Bash` it only warns. |
| `Stop` | Warn-first exit checks; blocks in `*.verify` without a fresh evidence receipt. |

The flow runs inside the `vibe` binary (`vibe flow …`, also `vibe-flow …`); hooks fail
open (exit 0, no output) on any internal error except a proven guard block. If the
orders are lost (a compaction, a missed turn), `vibe flow orders` recovers them.

```bash
vibe flow state get | vibe flow state set <target>   # read / move the cursor
vibe flow orders                                     # the current state's orders
vibe flow doctor                                     # flow health report (warn-only, always exits 0)
vibe flow render agents-md --check                   # is the AGENTS.md rules block current?
vibe flow policy decide <path>                       # the write-invariant verdict for a path
```

A root `vibe.json` (never rewritten by install) turns injected content
blocks on or off and adds your own — see [`flow/README.md` § Injection
config](flow/README.md#injection-config-vibejson). Flow also *delegates* to
external skills declared in [`flow/reference/deps.json`](flow/reference/deps.json)
(superpowers, feature-dev, reported by the Flow doctor); a missing one degrades,
never hard-fails.

### Today's layout

```text
your-repo/                     # after `vibe install --local`
├── .claude/ .codex/ .factory/ # per host: project plugin registration and settings (the plugin carries the hooks)
├── .opencode/ …               # OpenCode and OMP: the vibe.ts hook shim and commands
├── .agents/skills/            # spec, using-spec, vibe (materialized from the binary)
├── .vibe/install-state.json   # what this install created; `vibe uninstall --local` reverses it
├── .vibe/run/flow/state.json  # the flow cursor (gitignored)
├── docs/spec/                 # your durable project memory (never touched by install)
└── AGENTS.md                  # merged instructions block (CLAUDE.md may symlink here)
```

Only the hosts you wired appear. In **this** repo the canonical skill sources live at
[`spec/`](spec/) and [`flow/`](flow/), the plugin payload at
[`crates/vibe/payload/`](crates/vibe/payload/) and the installer in
[`crates/vibe/`](crates/vibe/); `.agents/skills/{spec,using-spec,vibe}` are
compatibility symlinks (three sibling skill dirs, `using-spec` never nested).

## Tests

```bash
bash tests/run.sh   # spec, flow, adapters, hookshim, engine, oracles, contracts, literals, skills, bootstrap, release + live vibe-spec checks
```

The full suite belongs to CI: locally, run one test by name
(`cargo test -p vibe --test cmd_doctor`). A full Rust run creates about 200 fixture
homes and workspaces and execs the debug `vibe` binary (108 MB), so budget minutes and
a scratch disk, not seconds. Every fixture home and container is reclaimed when it goes
out of scope; a run that is killed (`SIGKILL`, a cancelled card, a full disk) leaves its
directories behind, and the next run in the same temp root reclaims them from the record
the dead run left. Where the host cannot prove a dead owner (`/proc` unavailable, or not
Linux), the leftovers stay — cleanup is never guessed.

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

### One binary, one contract layer

`vibe` is the single entry point; `vibe spec`, `vibe flow` and the rest are
subcommands of it. `vibe-spec` and `vibe-flow` remain as compatibility symlinks to
`vibe`, so older instructions keep working, but there is one binary to install,
one version to pin and one `--version` to report (D52 supersedes the per-tool
release trains of D37/D38).

The crate boundaries are still real and still enforced: concerns compose through
file contracts and optional peer execution, not through code. The sole approved
tool-crate import is central `vibe -> vibe-spec`, which embeds the shared spec
application layer. The spec-only MCP adapter admits its reviewed rmcp/Tokio
dependency closure; this does not enable async/network dependencies in other
crates or core. `contracts/` holds versioned schemas and golden fixtures;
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
├── crates/{vibe-core,vibe-spec,vibe-flow,vibe-parity,vibe}/
├── spec/        # plugin: .claude-plugin/ skills/spec/ commands/ agents/ hooks/ bin/ opencode/ reference/ README.md
├── flow/        # plugin: … + state-machine.json policy.json bin/fallback/
├── instruct/    # plugin: … + blocks/ (shipped defaults)
├── contracts/   # schemas + goldens + run.sh
├── oracles/{js,bash}/ + MANIFEST.sha256
├── tests/parity/ (corpus, GREEN.hard)   tests/run.sh
├── install.sh                  # POSIX bootstrapper: fetch + verify the release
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

One `vibe install` wires the agents it finds; see [Install](#install) for the flags and
the per-host mechanism. Skills (`spec`, `using-spec`, `vibe`) reach every host; hooks run through
`"<absolute vibe path>" hook <event> --host <id>`.

| Host | Mechanism | Start the flow workflow | Known gap |
|---|---|---|---|
| **Claude Code** | embedded plugin (`claude plugin`) | `/flow` | — |
| **Codex** | embedded plugin (`codex plugin`), hooks inline in the manifest | `$vibe` (skill picker `/skills`) | hooks need a one-time trust in `/hooks` |
| **Factory Droid** | embedded plugin (`droid plugin`) | `/flow` | — |
| **OpenCode** | `vibe.ts` hook shim | `/flow` | Stop cannot force a continue |
| **OMP** | `vibe.ts` hook shim | skill invocation | — |
| **Hermes** | config-only (`config.yaml`) | skill invocation | Stop fires only after code edits |
| **Other `AGENTS.md` readers** | manual: the agent follows the `AGENTS.md` rules as prose | — | no hooks |

`vibe doctor` reports a host's gaps as named findings, not failures. Budgeted
instruction injection (`instruct`) remains ⏳ planned.

## Global store

`vibe` (crate `crates/vibe`) keeps one user-level store and projects it into Claude Code, Codex, OpenCode, Factory Droid, Hermes and OMP. Decision: [D48](docs/spec/decisions/d48-global-store-and-projection.md); tech note: [`cli-store.md`](docs/spec/tech/cli/cli-store.md).

**Shared configuration:** edit one source, then run `vibe config sync` to update the configured tools.

| Shared item | Source | How tools receive it |
|---|---|---|
| Root instructions | `AGENTS.md` in the store | Claude imports it; Codex and Droid receive managed copies; OpenCode reads it through the Vibe plugin. |
| MCP servers | `mcp.json` in the store | Vibe translates each definition into the tool's native configuration or OpenCode plugin. |
| Skills | Store `skills/` plus `store.json` → `skills.sources` | Links in `~/.claude/skills` and the shared `~/.agents/skills`; existing user-owned skills are preserved. |

Servers are shared across all enabled tools by default. Add `"harnesses": ["claude", "codex"]` inside a server definition to limit it; valid IDs also include `opencode` and `droid`.
Extra native MCP servers can coexist with Vibe. A same-named native server that Vibe does not own takes precedence; Vibe preserves it instead of taking it over.

After [building the central executable](#the-vibe-spec-binary), run `vibe install --toolkit "$PWD/.agents/skills"` from this checkout to register Vibe's `spec`, `using-spec` and `vibe` skills and wire detected tools.
Custom skill sources are directories containing child folders with `SKILL.md`. The store's `skills/` wins over extra sources; extra sources are searched in order.

This is local, one-way configuration sharing, not cloud/device sync or reverse-import of tool edits. It links skills and installs Vibe's OpenCode adapter; it does not install arbitrary marketplace plugins, synchronize every native setting, or replace project-level framework setup through `install.sh`.

```bash
vibe install [hosts] [--global|--local] [--dry-run]   # store init, plugin or shim per host, then sync
vibe config import-mcp ~/old/mcp.json                # merge servers; secrets become ${VIBE_<SERVER>_<FIELD>}
vibe config sync [--dry-run] [--json]                      # full projection, including Claude MCP via `claude mcp add-json`
vibe config status                                   # per-harness drift, skips, conflicts
vibe uninstall [--dry-run]                          # reverse exactly what vibe created; the store stays
```

**Breaking change:** Old invocations fail. Update external scripts to use these commands:

| Old command | Replacement |
|---|---|
| `vibe store init` | `vibe config init` |
| `vibe store import-mcp` | `vibe config import-mcp` |
| `vibe store status` | `vibe config status` |
| `vibe sync` | `vibe config sync` |

Store layout (`~/.config/vibe/`):

```text
store.json   # harness switches, extra skill sources
AGENTS.md    # root instructions, the single source
mcp.json     # {"mcpServers":{...}}
skills/      # one dir per skill, each with SKILL.md
```

`install` wires the harnesses it detects (configuration directory present, or its CLI `claude`, `codex`, `opencode`, `droid` on `PATH`); an undetected one gets a note, and a host flag (`--claude`, …) forces it. Without the `claude` CLI, `install` and `sync` skip the Claude MCP step with one note and exit 0; after you install the CLI, run `vibe config sync` once to project MCP.

After install, each harness session-start hook checks for store changes and re-projects when needed; an unchanged store can skip this work, so use `vibe config sync` to check target-only drift. When something changed, the hook prints one notice line: a `{"systemMessage":"vibe: …"}` JSON line for Claude, Codex and Factory (shown to you), plain text for OpenCode. The hook never injects instruction content and always exits 0. Claude MCP changes need `vibe config sync`; until you run it, every session start repeats the notice, and `vibe config status` shows `claude mcp: out of date`. vibe changes only its own marker blocks and the entries it recorded in `state.json`; everything else survives install, sync and uninstall.

**Secrets.** vibe never writes a secret it detects on import. Keep API keys in your environment and reference them as `${NAME}` placeholders in `mcp.json`; `vibe config import-mcp` does the replacement and prints variable names only (`--keep-literals` opts out). An env secret of a valid key `K` becomes `${K}` only when the name is unreserved in the store/input and earlier allocations; otherwise it gets a collision-free `${VIBE_<SERVER>_<FIELD>}` name. Credentials remain independently named across servers, even when their literal values match. Codex stdio cannot rename env variables: import warns and Codex skips an applicable server whose placeholder name differs from its env key. Headers and URLs get server-qualified names. Literals you write into `mcp.json` yourself are projected as written, with a `literal secret-looking value projected` note. URL userinfo is never rewritten and always warns.

Projection allows intentionally linked configuration roots and internal directory links. It refuses symlinked target files and descendant paths that escape the resolved root or cross dangling links. Linked read-only store inputs remain supported.

A heartbeat keeps the exclusive projection lock fresh during CLI work. Age alone does not prove its holder stopped. If a crash leaves a lock, `vibe doctor` identifies it; independently verify the holder stopped, then remove that exact lock file and retry. The same holds for the task workspace locks in the store (`workspaces.lock`, `workspace-<id>.lock`): a killed `vibe task` run leaves them, and `vibe doctor` lists each one with its age.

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
