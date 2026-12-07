---
type: area
code:
  - "crates/vibe/src/cmd/uninstall.rs"
  - "crates/vibe/src/cmd/doctor.rs"
  - "crates/vibe/src/localstate.rs"
  - "crates/vibe/src/legacy.rs"
updated: 2026-12-04
---

# Installer lifecycle

Part of [Installer](installer.md).

## Records and uninstall

- Global `state.json`: plugin actions (key `<host>` or `<host>@<repo>`), links, MCP,
  projection hashes. The store `~/.config/vibe` survives uninstall.
- `<repo>/.vibe/run/install-state.json`: pointer records `plugin`, `file`, `config` (actions
  live in global state), `block`, `lines`, `cursor`.
- `vibe uninstall` reverses recorded actions only. A pointer with no global record exits 1
  with a recovery hint (remove by hand, delete the record file). A missing host CLI drops
  the record with a Note, exit 0. Codex `--local` uninstall keeps the user plugin; the
  cursor is reported, never removed. A user-owned `vibe.ts` is never overwritten.

## Migration

`vibe install --local` on a repo with `.vibe/install-manifest.json` removes exactly the
actions it lists (`.claude/hooks/*`, `settings.json` merges) and the manifest; copied
`.agents/skills/*` stay. No manifest, nothing touched. Spec root and cursor are never touched.

The install record lives at `.vibe/run/install-state.json`. A pre-layout
`.vibe/install-state.json` is read as a fallback and removed once the next install or uninstall
saves the record under `run/`; the ignore lines that record lists are still removed by uninstall.

## Embedded flow data

The binary embeds the flow machine, policy and skill content. Repo `.agents/flow` data
wins when present; a repo with only a cursor runs from the embedded copy, guard and
Stop gate in-process.

## Doctor

`vibe doctor [hosts] [--local [DIR]] [--json]` checks plugin, hooks, hook binary
version and store projection per host. Capability gaps are named findings; see [known guard gaps](../tech/cli/cli-binary.md).

## Claude Code on the web

`vibe install --claude-cloud` is the cloud setup-script path ([D57](../decisions/d57-claude-code-cloud-install.md)).
It registers the marketplace at user scope, installs the plugin at project scope and
sets Claude's `instructionFiles` option to `claude-md-and-agents-md` unless every scanned
repo already reaches `AGENTS.md`. At a checkout parent it writes one marked block of
`@<repo>/AGENTS.md` imports into `<cwd>/CLAUDE.md`. `vibe uninstall --claude` reverses it
from the records. `vibe doctor` reports the cloud and instruction-reach checks. The README
recipe tries the release, then a git build, and exits 0 either way. Hook roots at a
checkout parent follow the event target; see D57.
