#!/usr/bin/env bash
# tests/live/smoke.sh — per-host live acceptance smoke for `vibe install`.
#
# Runs the BUILT vibe binary against the REAL host CLI inside a disposable HOME and prints one
# PASS / FAIL / SKIP line per step. It is an owner- or agent-run tool: it is not wired into
# tests/run.sh and it never calls a model.
#
# Usage: bash tests/live/smoke.sh <claude|codex|droid|opencode|hermes|omp|all> [--keep]
#   VIBE_BIN=<path>   the vibe binary (default: cargo build -p vibe, then target/debug|release/vibe)
#   SMOKE_KEEP=1      keep the disposable tree (same as --keep)
#   SMOKE_HERMES_NATIVE=1  also run `hermes hooks list` (it builds a ~700 MB Python runtime and
#                     may use the network, so it is off by default)
#
# Exit: 0 = no FAIL (a missing host CLI is a SKIP), 1 = at least one FAIL, 2 = usage error.
#
# Safety: every vibe and host-CLI call runs under `env -i` with HOME, the XDG_* roots and every
# host config-dir variable pointing into a mktemp tree. The run asserts that before it starts and
# checks afterwards that the real home was not touched. No step authenticates, prompts a model or
# needs the network. What only a live agent session can show is listed as `OWNER-RUN:`.
#
# Steps per host: install, host-native listing, doctor, prompt / session-start inject, blocked
# write, Stop gate, re-install no-op, uninstall restores the pre-install bytes. Then the same
# for `--local` in a temp git repo, then global + local together.
set -u

HOSTS="claude codex droid opencode hermes omp"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)"
REAL_HOME="${HOME:-}"
REAL_PATH="$PATH"

usage() {
  echo "usage: bash tests/live/smoke.sh <claude|codex|droid|opencode|hermes|omp|all> [--keep]" >&2
  exit 2
}

TARGET=""
KEEP="${SMOKE_KEEP:-0}"
for arg in "$@"; do
  case "$arg" in
    --keep) KEEP=1 ;;
    -h | --help) usage ;;
    -*) usage ;;
    *)
      if [ -n "$TARGET" ]; then usage; fi
      TARGET="$arg"
      ;;
  esac
done
[ -n "$TARGET" ] || usage
case "$TARGET" in
  all) RUN_HOSTS="$HOSTS" ;;
  claude | codex | droid | opencode | hermes | omp) RUN_HOSTS="$TARGET" ;;
  *) usage ;;
esac
if [ -z "$REAL_HOME" ]; then
  echo "FAIL: HOME is not set" >&2
  exit 1
fi

# --- reporting ---------------------------------------------------------------------------------
P=0
F=0
S=0
TP=0
TF=0
TS=0
HOST=""
pass() {
  printf 'PASS [%s:%s] %s\n' "$HOST" "$1" "$2"
  P=$((P + 1))
}
fail() {
  printf 'FAIL [%s:%s] %s\n' "$HOST" "$1" "$2"
  F=$((F + 1))
}
skip() {
  printf 'SKIP: [%s:%s] %s\n' "$HOST" "$1" "$2"
  S=$((S + 1))
}
gap() { printf 'GAP: %s: %s\n' "$HOST" "$*"; }
note() { printf 'NOTE: %s: %s\n' "$HOST" "$*"; }
owner() { printf 'OWNER-RUN: %s: %s\n' "$HOST" "$*"; }
show() { # <file> [lines] — indented excerpt of a file
  [ -s "$1" ] || return 0
  head -n "${2:-12}" "$1" | sed 's/^/    | /'
}
has() { grep -qF -- "$2" "$1" 2>/dev/null; } # <file> <fixed string>

if command -v sha256sum >/dev/null 2>&1; then
  sha() { sha256sum "$1" | cut -d' ' -f1; }
else
  sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
fi

# --- the binary --------------------------------------------------------------------------------
BIN_SRC=""
resolve_bin() {
  if [ -n "${VIBE_BIN:-}" ]; then
    if [ ! -x "$VIBE_BIN" ]; then
      echo "FAIL: VIBE_BIN=$VIBE_BIN is not executable" >&2
      exit 1
    fi
    BIN_SRC="$VIBE_BIN"
    return
  fi
  if command -v cargo >/dev/null 2>&1; then
    (cd "$ROOT" && cargo build -p vibe) >&2 || echo "NOTE: cargo build failed; trying an existing binary" >&2
  fi
  local c
  for c in "$ROOT/target/debug/vibe" "$ROOT/target/release/vibe"; do
    if [ -x "$c" ]; then
      BIN_SRC="$c"
      return
    fi
  done
  echo "FAIL: no vibe binary (set VIBE_BIN or run cargo build -p vibe)" >&2
  exit 1
}

# --- the sandbox -------------------------------------------------------------------------------
T=""
SB_HOME=""
BASE="${TMPDIR:-/tmp}"
BASE="${BASE%/}"

cleanup() {
  [ -n "$T" ] || return 0
  if [ "$KEEP" = 1 ]; then
    echo "NOTE: kept $T"
    return 0
  fi
  case "$T" in
    */vibe-smoke-*) rm -rf "$T" ;;
  esac
  T=""
}

new_sandbox() { # <host>
  cleanup
  T="$(mktemp -d "$BASE/vibe-smoke-$1.XXXXXX")" || exit 1
  T="$(cd "$T" && pwd -P)"
  SB_HOME="$T/home"
  mkdir -p "$SB_HOME" "$T/bin" "$T/tmp" "$T/out"
  cp "$BIN_SRC" "$T/bin/vibe"
  chmod +x "$T/bin/vibe"
}

# Every external call goes through here: the environment is rebuilt from nothing, and refuses to
# run unless HOME is inside the disposable tree.
sb() {
  case "$SB_HOME" in
    "$T"/*) ;;
    *)
      echo "FATAL: HOME $SB_HOME is outside the disposable tree" >&2
      exit 1
      ;;
  esac
  if [ "$SB_HOME" = "$REAL_HOME" ]; then
    echo "FATAL: HOME is the real home" >&2
    exit 1
  fi
  env -i \
    PATH="$T/bin:$REAL_PATH" \
    HOME="$SB_HOME" \
    XDG_CONFIG_HOME="$SB_HOME/.config" \
    XDG_DATA_HOME="$SB_HOME/.local/share" \
    XDG_STATE_HOME="$SB_HOME/.local/state" \
    XDG_CACHE_HOME="$SB_HOME/.cache" \
    CLAUDE_CONFIG_DIR="$SB_HOME/.claude" \
    CODEX_HOME="$SB_HOME/.codex" \
    HERMES_HOME="$SB_HOME/.hermes" \
    PI_CODING_AGENT_DIR="$SB_HOME/.omp/agent" \
    TMPDIR="$T/tmp" \
    TERM=dumb \
    LANG="${LANG:-C}" \
    USER="${USER:-smoke}" \
    LOGNAME="${USER:-smoke}" \
    "$@"
}

RC=0
OUT="" # stdout of the last run
ERR="" # stderr of the last run
# run <cwd> <stdin-file|-> <cmd...>
run() {
  local cwd="$1" in="$2"
  shift 2
  [ "$in" = - ] && in=/dev/null
  OUT="$T/out/last.out"
  ERR="$T/out/last.err"
  (cd "$cwd" && sb "$@") <"$in" >"$OUT" 2>"$ERR"
  RC=$?
}
keep_out() { # <name>
  cp "$OUT" "$T/out/$1.out"
  cp "$ERR" "$T/out/$1.err"
}

# snap <dir> <file>: path + sha256 (or link target) of every file and link, .git excluded.
snap() {
  (
    cd "$1" || exit 1
    find . -path ./.git -prune -o \( -type f -o -type l \) -print | LC_ALL=C sort | while IFS= read -r p; do
      if [ -L "$p" ]; then
        printf '%s -> %s\n' "$p" "$(readlink "$p")"
      else
        printf '%s  %s\n' "$p" "$(sha "$p")"
      fi
    done
  ) >"$2"
}

host_cli() { echo "$1"; } # every host's CLI is named like its id

# --- payloads, in each host's own shape ---------------------------------------------------------
# payload <event> <cwd> [file|attempt|active]
payload() {
  local ev="$1" cwd="$2" arg="${3:-}" tool key
  if [ "$HOST" = hermes ]; then
    case "$ev" in
      prompt) printf '{"hook_event_name":"pre_llm_call","session_id":"smoke","cwd":"%s","extra":{"user_message":"smoke prompt","is_first_turn":false}}\n' "$cwd" ;;
      session-start) printf '{"hook_event_name":"pre_llm_call","session_id":"smoke","cwd":"%s","extra":{"user_message":"smoke prompt","is_first_turn":true}}\n' "$cwd" ;;
      pre-tool) printf '{"hook_event_name":"pre_tool_call","session_id":"smoke","cwd":"%s","tool_name":"write_file","tool_input":{"path":"%s","content":"x"},"extra":{}}\n' "$cwd" "$arg" ;;
      stop) printf '{"hook_event_name":"pre_verify","session_id":"smoke","cwd":"%s","extra":{"attempt":%s,"coding":true,"changed_paths":["src/a.rs"]}}\n' "$cwd" "${arg:-0}" ;;
    esac
    return
  fi
  case "$ev" in
    prompt) printf '{"hook_event_name":"UserPromptSubmit","session_id":"smoke","cwd":"%s","prompt":"smoke prompt"}\n' "$cwd" ;;
    session-start) printf '{"hook_event_name":"SessionStart","session_id":"smoke","cwd":"%s","source":"startup"}\n' "$cwd" ;;
    stop) printf '{"hook_event_name":"Stop","session_id":"smoke","cwd":"%s","stop_hook_active":%s}\n' "$cwd" "${arg:-false}" ;;
    pre-tool)
      case "$HOST" in
        droid)
          tool=Create
          key=file_path
          ;;
        opencode | omp)
          tool="write"
          key=path
          ;;
        *)
          tool=Write
          key=file_path
          ;;
      esac
      printf '{"hook_event_name":"PreToolUse","session_id":"smoke","cwd":"%s","tool_name":"%s","tool_input":{"%s":"%s","content":"x"}}\n' "$cwd" "$tool" "$key" "$arg"
      ;;
  esac
}

# --- steps -------------------------------------------------------------------------------------
FLOW=""
# A bare git repo with a flow cursor. Nothing of the flow is seeded: the state machine, the
# policy and the guard come from the data embedded in the vibe binary, and the cursor is set the
# way a user sets it, with `vibe flow state set`.
make_flow_repo() {
  FLOW="$T/flowrepo"
  mkdir -p "$FLOW"
  (cd "$FLOW" && git init -q . && echo ok >README.md) >/dev/null 2>&1
  run "$FLOW" - vibe flow state set feature.design smoke
  if [ "$RC" -ne 0 ]; then
    fail flow-cursor "vibe flow state set feature.design smoke exit $RC (bare repo, embedded flow data)"
    show "$ERR"
    return 1
  fi
  return 0
}

step_native_listing() {
  case "$HOST" in
    claude)
      run "$T/repo" - claude plugin list
      if [ "$RC" -eq 0 ] && has "$OUT" "vibe@vibe" && has "$OUT" "Scope: user"; then
        pass native-list "claude plugin list shows vibe@vibe at user scope"
      else
        fail native-list "claude plugin list does not show vibe@vibe at user scope"
        show "$OUT"
      fi
      ;;
    codex)
      run "$T/repo" - codex plugin list
      if [ "$RC" -eq 0 ] && grep -E "vibe@vibe .*installed" "$OUT" >/dev/null 2>&1; then
        pass native-list "codex plugin list shows vibe@vibe installed"
      else
        fail native-list "codex plugin list does not show vibe@vibe installed"
        show "$OUT"
      fi
      ;;
    droid)
      run "$T/repo" - droid plugin list
      if [ "$RC" -eq 0 ] && grep -E "vibe@" "$OUT" >/dev/null 2>&1; then
        pass native-list "droid plugin list shows vibe"
      else
        fail native-list "droid plugin list does not show vibe"
        show "$OUT"
      fi
      ;;
    omp)
      run "$T/repo" - omp plugin list
      if [ "$RC" -eq 0 ] && has "$OUT" "vibe@vibe"; then
        pass native-list "omp plugin list shows vibe@vibe"
      else
        fail native-list "omp plugin list does not show vibe@vibe"
        show "$OUT"
      fi
      ;;
    opencode)
      local shim="$SB_HOME/.config/opencode/plugins/vibe.ts"
      if [ -f "$shim" ] && has "$shim" "--host" && has "$shim" "opencode"; then
        pass native-list "OpenCode plugin shim present: ${shim#"$SB_HOME"/}"
      else
        fail native-list "OpenCode plugin shim missing or does not call vibe hook --host opencode"
      fi
      skip native-list-cli "OpenCode has no plugin listing command"
      ;;
    hermes)
      local cfg="$SB_HOME/.hermes/config.yaml" n
      n="$(grep -c 'hook .* --host hermes' "$cfg" 2>/dev/null)"
      if [ "${n:-0}" -ge 5 ]; then
        pass native-list "config.yaml carries ${n} vibe hook commands"
      else
        fail native-list "config.yaml carries ${n:-0} vibe hook commands (want at least 5)"
      fi
      if [ "${SMOKE_HERMES_NATIVE:-0}" = 1 ]; then
        run "$T/repo" - hermes hooks list
        if [ "$RC" -eq 0 ] && grep -F -- "--host hermes" "$OUT" >/dev/null 2>&1; then
          pass native-list-cli "hermes hooks list shows the vibe hooks"
        else
          fail native-list-cli "hermes hooks list does not show the vibe hooks"
        fi
        show "$OUT" 20
      else
        skip native-list-cli "hermes hooks list builds a ~700 MB runtime and may use the network (SMOKE_HERMES_NATIVE=1 to run)"
      fi
      ;;
  esac
}

# step_doctor <id> <doctor args...>: exit 0, ok:true, no failure finding; then print the named gaps.
step_doctor() {
  local id="$1"
  shift
  run "$T/repo" - vibe doctor "$@" --json
  keep_out "$id"
  if [ "$RC" -eq 0 ] && has "$OUT" '"ok": true' && ! has "$OUT" '"severity": "failure"'; then
    pass "$id" "vibe doctor $* exit 0, ok, no failure findings"
  else
    fail "$id" "vibe doctor $* exit $RC"
    show "$OUT" 30
  fi
  # Findings are pretty-printed: name, then severity, on consecutive lines.
  awk '/"name":/ {n=$2; gsub(/[",]/,"",n)} /"severity":/ {s=$2; gsub(/[",]/,"",s); print s " " n}' "$OUT" 2>/dev/null |
    while read -r sev name; do
      case "$name" in
        codex-hook-trust-required | hermes-hooks-not-approved | opencode-no-stop-continue | hermes-stop-after-edits-only | apply-patch-guard-gap | droid-matchers-unverified | hook-cwd-may-differ)
          gap "doctor finding $name ($sev)"
          ;;
        *) note "doctor finding $name ($sev)" ;;
      esac
    done
}

hook() { run "$FLOW" "$2" vibe hook "$1" --host "$HOST"; } # <event> <payload-file>

step_hooks() {
  make_flow_repo || return 0
  local pf="$T/out/payload.json" state="$FLOW/.vibe/run/flow/state.json" key

  # (c) session-start and prompt inject
  payload session-start "$FLOW" >"$pf"
  hook session-start "$pf"
  keep_out session-start
  if [ "$RC" -ne 0 ] || [ ! -s "$OUT" ]; then
    fail session-start "session-start exit $RC, output empty"
    show "$ERR"
  elif [ "$HOST" = hermes ]; then
    if has "$OUT" '"context"' && has "$OUT" "Global instructions"; then
      pass session-start 'Hermes first turn injects the store instructions in {"context":…}'
    else
      fail session-start "Hermes first-turn context missing"
      show "$OUT"
    fi
  elif has "$OUT" '"additionalContext"'; then
    pass session-start "session-start injects the doctrine as additionalContext"
  else
    fail session-start "session-start output has no additionalContext"
    show "$OUT"
  fi

  key='"additionalContext"'
  [ "$HOST" = hermes ] && key='"context"'
  payload prompt "$FLOW" >"$pf"
  hook prompt "$pf"
  keep_out prompt
  if [ "$RC" -eq 0 ] && has "$OUT" "state=feature.design" && has "$OUT" "$key"; then
    pass prompt "prompt injects the level line (state=feature.design) as $key"
  else
    fail prompt "prompt exit $RC: no state=feature.design inside $key"
    show "$OUT"
    show "$ERR"
  fi
  owner "a real prompt in a live $HOST session (the model seeing the inject) was not run"

  # (d) a write to the flow cursor is refused; an ordinary write passes
  payload pre-tool "$FLOW" "$state" >"$pf"
  hook pre-tool "$pf"
  keep_out pre-tool-block
  if [ "$RC" -eq 2 ] && has "$OUT" '"decision":"block"'; then
    pass pre-tool-block "write to the flow cursor: exit 2 and decision block"
  else
    fail pre-tool-block "write to the flow cursor: exit $RC (want 2 with decision block)"
    show "$OUT"
    show "$ERR"
  fi
  payload pre-tool "$FLOW" "$FLOW/README.md" >"$pf"
  hook pre-tool "$pf"
  if [ "$RC" -eq 0 ] && [ ! -s "$OUT" ]; then
    pass pre-tool-allow "write to README.md passes silently"
  else
    fail pre-tool-allow "write to README.md: exit $RC, output not empty"
    show "$OUT"
  fi
  if [ "$HOST" = codex ] || [ "$HOST" = droid ]; then
    printf '{"hook_event_name":"PreToolUse","session_id":"smoke","cwd":"%s","tool_name":"apply_patch","tool_input":{"command":"*** Begin Patch\\n*** Update File: %s\\n@@\\n-a\\n+b\\n*** End Patch"}}\n' "$FLOW" "$state" >"$pf"
    hook pre-tool "$pf"
    if [ "$RC" -eq 2 ]; then
      pass pre-tool-patch "apply_patch to the flow cursor is refused"
    else
      gap "apply_patch text is not path-guarded (probe exit $RC): a patch to the flow cursor passes"
    fi
  fi

  # (e) the Stop gate: verify phase, edited code, no receipt
  if [ "$HOST" = opencode ]; then
    skip stop-gate "OpenCode has no Stop hook that can force a continue (named gap)"
    gap "OpenCode Stop cannot force the agent to continue; the shim only reports"
    return 0
  fi
  printf '{"flow":"feature","phase":"verify","feature":"smoke"}\n' >"$state"
  mkdir -p "$FLOW/src"
  echo 'fn main() {}' >"$FLOW/src/a.rs"
  local first=false again=true want=2
  if [ "$HOST" = hermes ]; then
    first=0
    again=1
    want=0 # Hermes pre_verify: decision block on stdout, exit 0
  fi
  payload stop "$FLOW" "$first" >"$pf"
  hook stop "$pf"
  keep_out stop
  if [ "$RC" -eq "$want" ] && has "$OUT" '"decision":"block"'; then
    pass stop-gate "Stop gate blocks once (exit $want, decision block)"
  else
    fail stop-gate "Stop gate: exit $RC (want $want with decision block)"
    show "$OUT"
    show "$ERR"
  fi
  payload stop "$FLOW" "$again" >"$pf"
  hook stop "$pf"
  if [ "$RC" -eq 0 ] && [ ! -s "$OUT" ]; then
    pass stop-once "the re-fire after the nudge passes (no loop)"
  else
    fail stop-once "the re-fire after the nudge: exit $RC, output not empty"
    show "$OUT"
  fi
  if [ "$HOST" = hermes ]; then
    gap "Hermes Stop (pre_verify) fires only after the agent edited code; live firing is owner-run"
  fi
  return 0
}

# compare <before> <after> <id> <desc>
compare() {
  if diff "$1" "$2" >"$T/out/$3.diff" 2>&1; then
    pass "$3" "$4"
  else
    fail "$3" "$4"
    show "$T/out/$3.diff" 30
  fi
}

# What a restore may legitimately leave behind, as path regexes over `snap` lines. Each entry is
# either user-owned by design or written by the host CLI itself, never by vibe:
#   home:  .config/vibe/ is the user's global store (kept by design, D48); the host CLI's own
#          files are emptied shells (no vibe wiring is left in them, `residue_clean` checks that).
#   repo:  the flow cursor is the user's (never removed); the host CLI's project settings shell.
residue_re() { # <home|repo>
  local common
  case "$1" in
    home) common='^\./\.config/vibe/' ;;
    repo) common='^\./\.vibe/run/' ;; # the cursor is the user's; run/ is runtime state
  esac
  case "$HOST:$1" in
    claude:home) echo "$common|^\./\.claude/(\.claude\.json|backups/|settings\.json |plugins/(installed_plugins|known_marketplaces)\.json |plugins/cache/vibe/)" ;;
    claude:repo) echo "$common|^\./\.claude/settings\.json " ;;
    codex:home) echo "$common|^\./\.codex/config\.toml " ;;
    droid:home) echo "$common|^\./\.factory/(cache/|certs/|host\.json |logs/|settings\.json |telemetry/)" ;;
    droid:repo) echo "$common|^\./\.factory/settings\.json " ;;
    omp:home) echo "$common|^\./\.omp/(logs/|marketplaces\.json |natives/|plugins/(installed_plugins|omp-plugins\.lock|project_registries)\.json )" ;;
    omp:repo) echo "$common|^\./\.omp/plugins/(installed_plugins|omp-plugins\.lock)\.json " ;;
    *) echo "$common" ;;
  esac
}

# compare_restored <home|repo> <before> <after> <id> <desc>: the restore check with the residue
# filter; the ignored files are listed so nothing is hidden.
compare_restored() {
  local scope="$1" re
  re="$(residue_re "$scope")"
  grep -vE "$re" "$2" >"$T/out/$4.before"
  grep -vE "$re" "$3" >"$T/out/$4.after"
  grep -E "$re" "$3" | cut -d' ' -f1 >"$T/out/$4.residue"
  if [ "$HOST:$scope" = droid:home ]; then
    # Host-owned config present before the run is user state, even though newly-created
    # empty host shells are allowed residue. The native diagnostic log is checked separately.
    grep -E '^\./\.factory/host\.json ' "$2" >"$T/out/$4.host-config-before" || :
    if [ -s "$T/out/$4.host-config-before" ]; then
      cut -d' ' -f1 "$T/out/$4.host-config-before" | while IFS= read -r f; do
        grep -F "${f}  " "$3" || :
      done >"$T/out/$4.host-config-after"
      compare "$T/out/$4.host-config-before" "$T/out/$4.host-config-after" "$4-host-config" "pre-existing Droid host configuration stays byte-identical"
    fi
  fi
  if [ -s "$T/out/$4.residue" ]; then
    compare "$T/out/$4.before" "$T/out/$4.after" "$4" "$5 (with the listed residue)"
  else
    compare "$T/out/$4.before" "$T/out/$4.after" "$4" "$5"
  fi
  if [ -s "$T/out/$4.residue" ]; then
    note "$4 ignores $(wc -l <"$T/out/$4.residue" | tr -d ' ') by-design or host-owned file(s): $(head -n 8 "$T/out/$4.residue" | tr '\n' ' ')"
  fi
}

# residue_clean <dir> <snapfile> <id>: the host-owned residue holds no vibe wiring.
residue_clean() {
  local dir="$1" bad="" f
  while IFS= read -r f; do
    case "$f" in
      ./.config/vibe/* | ./.claude/plugins/cache/* | ./.claude/backups/* | ./.claude/.claude.json | ./.vibe/run/* | ./.omp/logs/* | ./.factory/logs/*) continue ;;
    esac
    if grep -qi vibe "$dir/$f" 2>/dev/null; then bad="$bad $f"; fi
  done <"$T/out/$3.residue"
  if [ -z "$bad" ]; then
    pass "$3-clean" "no ignored leftover mentions vibe"
  else
    fail "$3-clean" "ignored leftovers still mention vibe:$bad"
  fi
}

# Droid may serialize its settings and leave an empty native plugin map after uninstall.
# Compare every parsed field, allowing only an absent-to-empty enabledPlugins transition and
# the exact official registration whose native source and catalogue bytes are checked below.
droid_settings_check() {
  local before="$1" id="$2" result
  if [ ! -f "$before" ]; then return 0; fi
  if result="$(python3 - "$before" "$SB_HOME/.factory/settings.json" <<'PYJSON'
import json, sys
try:
    with open(sys.argv[1]) as f:
        before = json.load(f)
    with open(sys.argv[2]) as f:
        after = json.load(f)
    if not isinstance(before, dict) or not isinstance(after, dict):
        raise ValueError("settings must be JSON objects")
    empty_shell = "enabledPlugins" not in before and after.get("enabledPlugins") == {}
    if empty_shell:
        del after["enabledPlugins"]
    added_official = False
    old_markets = before.get("extraKnownMarketplaces", {})
    new_markets = after.get("extraKnownMarketplaces", {})
    official = {"source": {"source": "github", "repo": "anthropics/claude-plugins-official"}}
    if isinstance(old_markets, dict) and isinstance(new_markets, dict) and "claude-plugins-official" not in old_markets and new_markets.get("claude-plugins-official") == official:
        del new_markets["claude-plugins-official"]
        if "extraKnownMarketplaces" not in before and not new_markets:
            del after["extraKnownMarketplaces"]
        added_official = True
    if before != after:
        raise ValueError("pre-existing settings changed")
    notes = []
    if empty_shell:
        notes.append("empty enabledPlugins added by Droid")
    if added_official:
        notes.append("official marketplace registration retained by Droid")
    print(", ".join(notes) if notes else "all settings fields preserved")
except (OSError, ValueError) as exc:
    print(str(exc))
    sys.exit(1)
PYJSON
)"; then
    pass "$id-settings" "pre-existing Droid settings preserved: $result"
  else
    fail "$id-settings" "Droid settings differ: $result"
  fi
}

# Droid retains the official third-party catalogue by design. Capture its exact files after a
# fresh install and require every byte to survive uninstall; do not filter any changed file.
droid_catalog_capture() {
  grep -E '^\./\.factory/plugins/(known_marketplaces/claude-plugins-official-[^/]+\.json |marketplaces/claude-plugins-official/)' "$1" >"$2" || :
  if ! grep -qE '^\./\.factory/plugins/known_marketplaces/claude-plugins-official-[^/]+\.json ' "$2" ||
    ! grep -qE '^\./\.factory/plugins/marketplaces/claude-plugins-official/\.claude-plugin/marketplace\.json ' "$2"; then
    fail "$3" "official catalogue registration or manifest missing"
    return 1
  fi
}

droid_catalog_check() {
  local expected="$1" after="$2" id="$3"
  grep -Fxf "$expected" "$after" >"$T/out/$id.catalog-after" || :
  compare "$expected" "$T/out/$id.catalog-after" "$id-catalog" "retained official catalogue bytes match the installed catalogue"
  run "$T/repo" - droid plugin marketplace list
  if [ "$RC" -eq 0 ] && grep -qE 'claude-plugins-official[[:space:]]+github:anthropics/claude-plugins-official' "$OUT" && ! grep -qiE 'vibe|/vibe-smoke-.*/home/\.local/share/vibe' "$OUT"; then
    pass "$id-marketplaces" "official marketplace remains registered at its native source, without a Vibe marketplace"
  else
    fail "$id-marketplaces" "marketplace listing does not preserve the official source or still names Vibe"
    show "$OUT" 8
    show "$ERR" 4
  fi
  run "$T/repo" - droid plugin list
  if [ "$RC" -eq 0 ] && ! grep -qiE 'vibe@|superpowers@claude-plugins-official' "$OUT"; then
    pass "$id-plugins" "Vibe and its installed extra are absent from the native plugin list"
  else
    fail "$id-plugins" "native plugin listing still contains Vibe or its installed extra"
    show "$OUT" 8
    show "$ERR" 4
  fi
}

# The global leg: install, list, doctor, hooks, re-install, uninstall.
leg_global() {
  local s0="$T/out/snap0.txt" s1="$T/out/snap1.txt" s2="$T/out/snap2.txt" s3="$T/out/snap3.txt"
  if [ "$HOST" = droid ]; then
    mkdir -p "$SB_HOME/.factory"
    printf '%s\n' '{"userOwnedSmoke":{"nested":["unchanged"]},"enabledPlugins":{"other@unrelated":false}}' >"$SB_HOME/.factory/settings.json"
    cp "$SB_HOME/.factory/settings.json" "$T/out/global-settings-before.json"
  fi
  snap "$SB_HOME" "$s0"
  run "$T/repo" - vibe install "--$HOST" --global
  keep_out install
  if [ "$RC" -eq 0 ]; then
    pass install "vibe install --$HOST --global exit 0"
  else
    fail install "vibe install --$HOST --global exit $RC"
    show "$ERR"
  fi
  show "$OUT" 14
  if [ "$HOST" = droid ]; then
    snap "$SB_HOME" "$T/out/catalog-install-snap"
    droid_catalog_capture "$T/out/catalog-install-snap" "$T/out/catalog-installed" uninstall || :
  fi
  step_native_listing
  step_doctor doctor "--$HOST"
  step_hooks

  snap "$SB_HOME" "$s1"
  run "$T/repo" - vibe install "--$HOST" --global
  keep_out reinstall
  snap "$SB_HOME" "$s2"
  if [ "$RC" -ne 0 ]; then
    fail reinstall "re-install exit $RC"
    show "$ERR"
  else
    if [ "$HOST" = droid ]; then
      # Droid writes its own diagnostic log when listing plugins.
      grep -v '^\./\.factory/logs/droid-log-single\.log  ' "$s1" > "$T/out/reinstall-before.txt" || :
      grep -v '^\./\.factory/logs/droid-log-single\.log  ' "$s2" > "$T/out/reinstall-after.txt" || :
      compare "$T/out/reinstall-before.txt" "$T/out/reinstall-after.txt" reinstall-noop "re-install leaves all non-log files byte-identical"
    else
      compare "$s1" "$s2" reinstall-noop "re-install leaves every file byte-identical"
    fi
  fi
  if [ "$RC" -eq 0 ] && grep -qE 'uninstall|marketplace remove' "$OUT" 2>/dev/null; then
    note "re-install re-ran host plugin commands (uninstall / marketplace remove) although it should be a no-op"
  fi
  show "$OUT" 8

  run "$T/repo" - vibe uninstall "--$HOST" --global
  keep_out uninstall
  snap "$SB_HOME" "$s3"
  if [ "$RC" -eq 0 ]; then
    pass uninstall "vibe uninstall --$HOST --global exit 0"
  else
    fail uninstall "vibe uninstall --$HOST --global exit $RC"
    show "$ERR"
  fi
  show "$OUT" 14
  if [ "$HOST" = droid ] && [ -s "$T/out/catalog-installed" ]; then
    droid_catalog_check "$T/out/catalog-installed" "$s3" uninstall
    droid_settings_check "$T/out/global-settings-before.json" uninstall
    grep -Fvx -f "$T/out/catalog-installed" "$s3" >"$T/out/snap3-without-verified-catalog" || :
    s3="$T/out/snap3-without-verified-catalog"
  fi
  compare_restored home "$s0" "$s3" uninstall-restores "uninstall restores the pre-install home bytes"
  residue_clean "$SB_HOME" "$s3" uninstall-restores
}

new_repo() { # <dir>
  rm -rf "$1"
  mkdir -p "$1"
  (cd "$1" && git init -q . && echo ok >README.md) >/dev/null 2>&1
}

# The local leg: a temp git repo as cwd.
leg_local() {
  local r="$T/lrepo" o="$T/out"
  new_repo "$r"
  snap "$r" "$o/lsnap0.txt"
  snap "$SB_HOME" "$o/lhome0.txt"
  run "$r" - vibe install "--$HOST" --local
  keep_out local-install
  if [ "$RC" -eq 0 ]; then
    pass local-install "vibe install --$HOST --local exit 0"
  else
    fail local-install "vibe install --$HOST --local exit $RC"
    show "$ERR"
  fi
  show "$OUT" 14
  if [ -f "$r/.vibe/run/flow/state.json" ] && [ -f "$r/AGENTS.md" ] && [ -f "$r/.vibe/run/install-state.json" ]; then
    pass local-init "repo init: AGENTS.md block, flow cursor, install-state.json"
  else
    fail local-init "repo init files missing (AGENTS.md, .vibe/run/flow/state.json, .vibe/run/install-state.json)"
  fi
  # A bare repo: the flow data comes from the binary, so the flow must work right after install.
  run "$r" - vibe flow state set feature.design smoke
  if [ "$RC" -eq 0 ]; then
    pass local-flow-data "bare repo after --local: vibe flow state set works from the embedded state machine"
  else
    fail local-flow-data "bare repo after --local: 'vibe flow state set' exit $RC"
    show "$ERR" 3
  fi
  # The acceptance result for a plain install: only what `vibe install --local` left.
  local pf="$T/out/payload.json"
  FLOW="$r"
  payload pre-tool "$r" "$r/.vibe/run/flow/state.json" >"$pf"
  hook pre-tool "$pf"
  if [ "$RC" -eq 2 ] && has "$OUT" '"decision":"block"'; then
    pass local-guard "a write to the flow cursor is refused after --local"
  else
    fail local-guard "a write to the flow cursor passes after --local (exit $RC)"
    show "$ERR" 3
  fi
  payload prompt "$r" >"$pf"
  hook prompt "$pf"
  if [ "$RC" -eq 0 ] && has "$OUT" "state=" && ! has "$OUT" "state=unknown"; then
    pass local-prompt "the prompt inject names the flow state after --local"
  else
    fail local-prompt "the prompt inject does not name the flow state after --local (exit $RC)"
    show "$OUT" 3
  fi
  if [ "$HOST" != opencode ]; then
    local first=false want=2
    if [ "$HOST" = hermes ]; then
      first=0
      want=0
    fi
    printf '{"flow":"feature","phase":"verify","feature":"smoke"}\n' >"$r/.vibe/run/flow/state.json"
    mkdir -p "$r/src"
    echo 'fn main() {}' >"$r/src/a.rs"
    payload stop "$r" "$first" >"$pf"
    hook stop "$pf"
    if [ "$RC" -eq "$want" ] && has "$OUT" '"decision":"block"'; then
      pass local-stop "the Stop gate fires after --local (exit $want, decision block)"
    else
      fail local-stop "the Stop gate does not fire after --local (exit $RC)"
      show "$ERR" 3
    fi
    rm -rf "$r/src"
  fi
  step_doctor local-doctor "--$HOST" --local "$r"
  snap "$r" "$o/lsnap1.txt"
  snap "$SB_HOME" "$o/lhome1.txt"
  run "$r" - vibe install "--$HOST" --local
  keep_out local-reinstall
  snap "$r" "$o/lsnap2.txt"
  snap "$SB_HOME" "$o/lhome2.txt"
  if [ "$RC" -ne 0 ]; then
    fail local-reinstall "local re-install exit $RC"
    show "$ERR"
  else
    compare "$o/lsnap1.txt" "$o/lsnap2.txt" local-reinstall-repo "local re-install leaves the repo byte-identical"
    compare "$o/lhome1.txt" "$o/lhome2.txt" local-reinstall-home "local re-install leaves the home byte-identical"
  fi
  run "$r" - vibe uninstall "--$HOST" --local
  keep_out local-uninstall
  snap "$r" "$o/lsnap3.txt"
  snap "$SB_HOME" "$o/lhome3.txt"
  if [ "$RC" -eq 0 ]; then
    pass local-uninstall "vibe uninstall --$HOST --local exit 0"
  else
    fail local-uninstall "vibe uninstall --$HOST --local exit $RC"
    show "$ERR"
  fi
  show "$OUT" 10
  compare_restored repo "$o/lsnap0.txt" "$o/lsnap3.txt" local-restores-repo "local uninstall restores the repo bytes"
  residue_clean "$r" "$o/lsnap3.txt" local-restores-repo
  # The global store a local install ensures stays by design (D48); a global uninstall removes it,
  # so nothing a project-scope install put in the home may outlive the two uninstalls.
  run "$r" - vibe uninstall "--$HOST" --global
  keep_out local-global-uninstall
  snap "$SB_HOME" "$o/lhome4.txt"
  if [ "$RC" -eq 0 ]; then
    compare_restored home "$o/lhome0.txt" "$o/lhome4.txt" local-global-restores "local then global uninstall restores the home bytes"
    residue_clean "$SB_HOME" "$o/lhome4.txt" local-global-restores
  else
    fail local-global-restores "global uninstall after local exit $RC"
    show "$ERR"
  fi
}

# Global and local together: the order a real user does it in.
leg_both() {
  local r="$T/brepo" o="$T/out" lrc
  new_repo "$r"
  if [ "$HOST" = droid ]; then
    run "$r" - droid plugin marketplace add https://github.com/anthropics/claude-plugins-official.git
    if [ "$RC" -ne 0 ]; then
      fail both-preexisting "could not pre-register the shared official marketplace"
      show "$ERR" 8
      return 0
    fi
    pass both-preexisting "registered the official marketplace before Vibe installation"
    if [ -f "$SB_HOME/.factory/settings.json" ]; then
      cp "$SB_HOME/.factory/settings.json" "$o/both-settings-before.json"
    fi
  fi
  snap "$SB_HOME" "$o/bsnap0.txt"
  run "$r" - vibe install "--$HOST" --global
  if [ "$RC" -ne 0 ]; then
    fail both-global "global install exit $RC"
    show "$ERR"
    return 0
  fi
  run "$r" - vibe install "--$HOST" --local
  keep_out both-local
  if [ "$HOST" = droid ]; then
    # Droid refuses a project install of a plugin already installed at user scope: one scope per
    # host (README). The refusal must be loud and name the cause.
    if [ "$RC" -ne 0 ] && has "$ERR" "already installed at user scope"; then
      pass both-install "droid refuses --local over a user-scope install, loudly (exit $RC)"
      gap "Droid: choose one scope per host; a project install of a user-scope plugin is refused by Droid"
    else
      fail both-install "droid --local after --global: exit $RC without the expected refusal"
      show "$ERR" 8
    fi
  elif [ "$RC" -eq 0 ] && ! grep -qiE 'failed|✘' "$ERR"; then
    pass both-install "--global then --local in one HOME: both exit 0, no host-CLI failure"
  else
    fail both-install "--local after --global: exit $RC"
    show "$ERR" 8
  fi
  if [ "$HOST" = droid ]; then
    skip both-doctor "droid: no project install exists to check (one scope per host)"
  else
    step_doctor both-doctor "--$HOST" --local "$r"
  fi
  run "$r" - vibe uninstall "--$HOST" --local
  lrc=$RC
  run "$r" - vibe uninstall "--$HOST" --global
  keep_out both-uninstall
  snap "$SB_HOME" "$o/bsnap3.txt"
  if [ "$lrc" -eq 0 ] && [ "$RC" -eq 0 ]; then
    pass both-uninstall "uninstall --local then --global exit 0"
  else
    fail both-uninstall "uninstall --local exit $lrc, --global exit $RC"
    show "$ERR"
  fi
  if [ "$HOST" = droid ]; then
    droid_catalog_capture "$o/bsnap0.txt" "$o/both-catalog-before" both || :
    if [ -s "$o/both-catalog-before" ]; then
      droid_catalog_check "$o/both-catalog-before" "$o/bsnap3.txt" both
      droid_settings_check "$o/both-settings-before.json" both
    fi
  fi
  compare_restored home "$o/bsnap0.txt" "$o/bsnap3.txt" both-restores "both uninstalled: the home is back to its pre-install bytes"
  residue_clean "$SB_HOME" "$o/bsnap3.txt" both-restores
}

# begin_leg <name>: a fresh disposable tree per leg, so no leg inherits another's leftovers.
begin_leg() {
  new_sandbox "$HOST"
  local want
  want="$(sb sh -c "printf %s \"\$HOME\"")"
  if [ "$want" != "$SB_HOME" ] || [ "$SB_HOME" = "$REAL_HOME" ]; then
    fail sandbox "HOME is $want, not $SB_HOME"
    return 1
  fi
  echo "--- $1 (HOME=$SB_HOME) ---"
  local ver
  ver="$(sb "$(host_cli "$HOST")" --version 2>&1 | grep -v WARNING | grep -E '[0-9]+\.[0-9]+' | head -n 1)"
  [ -n "$ver" ] || ver="(the CLI prints no version under a disposable HOME)"
  printf 'cli: %s\nvibe: %s\n' "$ver" "$(sb vibe --version 2>&1 | head -n 1)"
  new_repo "$T/repo"
}

run_host() {
  HOST="$1"
  P=0
  F=0
  S=0
  local cli
  cli="$(host_cli "$HOST")"
  echo "=== $HOST ==="
  if ! command -v "$cli" >/dev/null 2>&1; then
    skip host-cli "$cli is not on PATH; nothing to test"
    TS=$((TS + S))
    return 0
  fi
  printf 'host: %s\nbinary: %s\ndate: %s\n' "$HOST" "$BIN_SRC" "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  if begin_leg global; then leg_global; fi
  if begin_leg local; then leg_local; fi
  if begin_leg "global + local"; then leg_both; fi
  echo "--- $HOST: $P pass, $F fail, $S skip ---"
  TP=$((TP + P))
  TF=$((TF + F))
  TS=$((TS + S))
}

# --- main ----------------------------------------------------------------------------------------
MARKER="$(mktemp "$BASE/vibe-smoke-marker.XXXXXX")"
trap 'cleanup; rm -f "$MARKER"' EXIT
resolve_bin
echo "vibe smoke: hosts=[$RUN_HOSTS] binary=$BIN_SRC"

for h in $RUN_HOSTS; do
  run_host "$h"
done

# Real-home check: the host config dirs, with a marker made before anything ran.
echo "=== real home check ==="
HITS="$BASE/vibe-smoke-hits.$$"
: >"$HITS"
for d in .claude .codex .factory .config/opencode .hermes .omp .config/vibe .local/state/vibe .local/share/vibe; do
  if [ -e "$REAL_HOME/$d" ]; then
    find "$REAL_HOME/$d" -newer "$MARKER" 2>/dev/null | head -n 5 | sed "s|^$REAL_HOME|~|" >>"$HITS"
  fi
done
if [ -s "$HITS" ]; then
  echo "REALHOME-HIT: files under the real home are newer than the run start (a running agent writes there too; the path-leak check below decides):"
  sed 's/^/    | /' "$HITS"
else
  echo "real home: no file newer than the run start under the host config dirs"
fi
rm -f "$HITS"
# Authoritative check: no real config may name a disposable path.
LEAK=0
for f in .claude/settings.json .claude/plugins/known_marketplaces.json .claude/plugins/installed_plugins.json \
  .codex/config.toml .factory/settings.json .hermes/config.yaml .config/vibe/store.json .local/state/vibe/state.json; do
  if [ -f "$REAL_HOME/$f" ] && grep -q "vibe-smoke-" "$REAL_HOME/$f" 2>/dev/null; then
    echo "FAIL [all:real-home] ~/$f names a disposable path"
    LEAK=1
  fi
done
if [ "$LEAK" -eq 0 ]; then
  echo "PASS [all:real-home] path-leak check: no real host config or vibe state names a disposable path (mtime hits, if any, are listed above)"
  TP=$((TP + 1))
else
  TF=$((TF + 1))
fi
echo "=== total: $TP pass, $TF fail, $TS skip ==="
[ "$TF" -eq 0 ]
