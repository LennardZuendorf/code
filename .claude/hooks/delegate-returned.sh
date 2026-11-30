#!/usr/bin/env bash
# delegate-returned.sh — vibe flow event hook (Claude Code PostToolUse adapter).
#
# Event: PostToolUse, matcher Agent|Task. This file is ONLY the adapter: the work
# happens in `flow/bin/hook.sh delegate-returned`, which routes to the node
# engine (the vibe-flow binary does not know this event). The engine prints the
# `additionalContext` JSON that puts the conductor's decision rule next to the
# returned delegate's result; it always exits 0 and prints nothing when it has
# nothing to say.
set -euo pipefail

HOOKS_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
ROOT="${CLAUDE_PROJECT_DIR:-$PWD}"

SHIM="${VIBE_FLOW_SHIM:-$ROOT/.agents/skills/vibe/bin/hook.sh}"
[[ -f "$SHIM" ]] || SHIM="$HOOKS_DIR/../../flow/bin/hook.sh"
if [[ ! -f "$SHIM" ]]; then
  echo "vibe: flow hook shim not found ($SHIM) — the delegate-returned event line is NOT delivered" >&2
  exit 0
fi

exec "${BASH:-bash}" "$SHIM" delegate-returned
