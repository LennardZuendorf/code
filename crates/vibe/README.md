# vibe

`vibe` is the command-line front door: one global store of instructions, MCP servers and skills, projected into every supported agent harness, plus the embedded spec, flow and task commands.

## What it owns

- The global store at `~/.config/vibe` and its projection into each harness (`store/`, `adapters/`).
- `vibe install`, `vibe uninstall`, `vibe doctor` and `vibe config`.
- The hook engine behind `vibe hook` and each harness's hook payload (`hookengine/`, `hooks_json.rs`).
- Multi-repository task workspaces (`workspace/`, `vibe task`).
- Multicall dispatch: the `vibe-spec` and `vibe-flow` links run this same binary (`lib.rs`, `links.rs`).
- The terminal UI (`ui/`) and the harness table (`paths.rs`).

## Siblings

It links `vibe-core` for shared primitives and embeds `vibe-flow` and `vibe-spec` behind `vibe flow` and `vibe spec`. The tool crates never link each other.
