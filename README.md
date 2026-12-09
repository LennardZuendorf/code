<div align="center">

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/img/banner-still.png">
  <img src="docs/img/banner.gif" alt="Vibe Kit: vibe coding with structure." width="100%">
</picture>

[![status](https://img.shields.io/badge/status-v0.6.0-D4FF00?style=flat&labelColor=0A0A0C&color=D4FF00)](CHANGELOG.md)
[![license](https://img.shields.io/badge/license-MIT-D4FF00?style=flat&labelColor=0A0A0C&color=D4FF00)](LICENSE)
[![built with](https://img.shields.io/badge/built%20with-rust-D4FF00?style=flat&labelColor=0A0A0C&color=D4FF00)](#install)

**Vibe coding with structure.** Specs, a gated flow, headless review, task workspaces and one config store for every agent you use. One Rust binary.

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

**Just ask Claude to install vibe.** In a Claude Code session, paste:

> Install vibe for me: `git clone https://github.com/LennardZuendorf/vibe`, then
> `cargo install --locked --path crates/vibe`, then run `vibe install` and answer what
> it asks.

The current checkout's `vibe install` asks which of the agents it found to wire and, inside a repository,
whether to write for this machine or this repository. It then installs the skills, the
plugin and the tooling the skills use, and prints one line per item — `installed`,
`present`, `missing` or `not-needed`, with the reason. `Enter` accepts the detected set and this machine's store. Confirm with `y` before installation; `--yes` accepts the defaults without a prompt.

The script is the automatic path for machines with no checkout (and what the cloud setup
script runs). This pinned command installs release 0.5.0, whose installer predates the dialog described above. It installs the binary only; `vibe install` does the wiring:

```bash
curl -fsSL https://raw.githubusercontent.com/LennardZuendorf/vibe/v0.6.0/install.sh | sh -s -- --version 0.5.0
vibe install
```

`install.sh` downloads the tarball for your platform, checks it against `SHA256SUMS` and installs `vibe` into `~/.local/bin`. macOS and Linux, x86_64 and aarch64. On Homebrew: `brew install LennardZuendorf/tap/vibe-kit`, then `vibe install`. If the release download fails, `--from-source` enables the bootstrapper’s source-build fallback (needs cargo). To build the current default branch, use the checkout recipe below.

From source (Rust 1.88):

```bash
git clone https://github.com/LennardZuendorf/vibe
cd vibe
cargo install --locked --path crates/vibe
vibe install
```

Run `vibe --version` to see the source revision when available.

### What `vibe install` installs

One manifest declares every piece of tooling the shipped skills assume, and both
`vibe install` and `vibe doctor` read it — they cannot disagree about what is there.

| Item | How it arrives | Needed by | Required |
|---|---|---|---|
| `vibe-spec`, `vibe-flow` | links beside the binary, by `vibe install` | every agent | yes |
| `superpowers` | official Claude plugin marketplace, through the host's CLI | Claude, Codex, Droid, OMP | yes |
| `feature-dev` | same marketplace | Claude | yes |
| `bash`, `jq`, `git` | must already be on `PATH`; vibe reports the fix, never installs it | every agent | no |

The set is the union of the agents you wire, deduplicated: an agent that was not
detected contributes nothing, and the report says `not-needed — claude not detected`
rather than installing its tooling anyway. A required item that is still missing makes
the run exit non-zero and names itself — a half-install is never green. `vibe doctor`
lists every item in the same words, and `--json` carries the same rows.

`--only=<item>` narrows the manifest items this run plans (`--only=superpowers`), and
`--scope=repo|user|global` names the place. `user` and `global` are the same store in
this build — vibe keeps one user store — so `global` is accepted as the alias you may
have read in the docs.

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

### Claude Code on the web

A web session starts in a fresh container, so vibe is installed by the
environment's setup script rather than committed as a hook. Commit the
repository's `AGENTS.md` vibe block first, from a local checkout:
`vibe install --claude --local`.

Then paste this into the environment's setup script (Claude Code on the web →
environment → setup script):

```bash
#!/bin/bash
# vibe for Claude Code on the web. Never blocks the session.
if curl -fsSL https://raw.githubusercontent.com/LennardZuendorf/vibe/main/install.sh -o "$HOME/.vibe-install.sh" \
  && sh "$HOME/.vibe-install.sh"; then
  if "$HOME/.local/bin/vibe" install --help 2>&1 | grep -q -- '--claude-cloud'; then
    "$HOME/.local/bin/vibe" install --claude-cloud || echo "vibe: plugin step failed" >&2
  else
    echo "vibe: installed version predates --claude-cloud; plugin skipped" >&2
  fi
else
  echo "vibe: install failed; session continues without vibe" >&2
fi
exit 0
```

It installs the latest release and registers only the Claude plugin at user
scope — nothing is written into the repo. No version is pinned: a container
start always gets the current release, so a fix ships to cloud sessions without
anyone editing the script, and the trade-off is that a bad release reaches them
too. Pin with `sh "$HOME/.vibe-install.sh" --version X.Y.Z` if you need the old
behaviour.

- Every step soft-fails and the script exits 0, so a failed install never blocks a session.
- Allow these hosts in the environment's network settings: `github.com` (git and releases), `objects.githubusercontent.com` and `release-assets.githubusercontent.com` (release asset redirects), and `raw.githubusercontent.com` (`install.sh`). Without them the release asset can answer 403 behind a proxy.
- For a faster cold start, bake `vibe` into the environment image instead; the script's `vibe` lookup finds it on `PATH`.
- Check the result in a session with `vibe doctor`.
- Limits: `vibe uninstall --claude` reverses a cloud install only from its recorded state; a container rebuilt without that state has nothing to reverse.
- This is for Claude Code on the web. Other cloud agents (Codex cloud, Factory/Droid cloud) are not supported yet.

**Hosts and scope.** `vibe install` takes host flags and a scope:

```bash
vibe install                          # every detected agent (CLI on PATH or config dir present), this machine's store
vibe install --claude --codex         # only these; a named host without its CLI is an error
vibe install --all                    # every host; a host without its CLI is a skip note
vibe install --local                  # this repository: project config, AGENTS.md block, flow cursor
vibe install --scope=repo             # the same as --local, resolved from the git root of cwd
vibe install --scope=user             # this machine's store (--scope=global is the same store)
vibe install --only=superpowers       # plan only this tooling-manifest item
vibe install --yes                    # accept the defaults, ask nothing (the cloud path)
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
├── .vibe/run/                 # runtime only, gitignored: install record, flow cursor, markers
├── .vibe/install-state.json   # (pre-layout installs; read, migrated under run/ on the next install)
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

Phases 0–4 and the v0.5 CLI front door are tracked in [docs/roadmap](docs/roadmap/README.md); release notes are in the [changelog](CHANGELOG.md).

## License

[MIT](LICENSE) © 2026 Lennard Zündorf
