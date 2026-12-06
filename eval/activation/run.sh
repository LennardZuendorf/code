#!/usr/bin/env bash
# Activation eval: does an agent load the skill a realistic request needs?
#
# One agent run per case costs tokens; this is a measurement, not a unit test.
# Exit 2 means the harness could not measure at all. Exit 1 means at least one
# case failed or could not be observed. Nothing here reports a pass it did not
# see in a transcript.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: eval/activation/run.sh [options]

Options:
  --limit N        Run at most N selected cases (cost guard).
  --case ID        Run only this case; repeatable.
  --timeout SEC    Per-case wall clock limit (default 300).
  --keep           Keep the scratch tree and print its path.
  --list           Print case ids and what they expect, then exit 0.
  -h, --help       Print this help.

Environment:
  VIBE_BIN          vibe binary to install from (default: build this checkout).
  VIBE_EVAL_MODEL   opencode model id (default: the model in opencode.json).
  VIBE_EVAL_AGENT   agent CLI (default: opencode).
  VIBE_EVAL_CACHE   build cache root (default: ~/.cache/vibe-activation).
  OPENCODE_CONFIG   opencode config to copy provider settings from.
EOF
}

ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
EVAL_DIR=$ROOT/eval/activation
CASES=$EVAL_DIR/cases.json
FIXTURES=$EVAL_DIR/fixtures
OVERLAYS=$EVAL_DIR/overlays

AGENT=${VIBE_EVAL_AGENT:-opencode}
MODEL=${VIBE_EVAL_MODEL:-}
TIMEOUT=300
LIMIT=0
KEEP=0
LIST=0
FILTERS=""

while [ $# -gt 0 ]; do
  case "$1" in
    --limit)
      [ $# -ge 2 ] || { echo "missing value for --limit" >&2; exit 2; }
      LIMIT=$2
      shift 2
      ;;
    --limit=*)
      LIMIT=${1#*=}
      shift
      ;;
    --case)
      [ $# -ge 2 ] || { echo "missing value for --case" >&2; exit 2; }
      FILTERS=$FILTERS$2$'\n'
      shift 2
      ;;
    --case=*)
      FILTERS=$FILTERS${1#*=}$'\n'
      shift
      ;;
    --timeout)
      [ $# -ge 2 ] || { echo "missing value for --timeout" >&2; exit 2; }
      TIMEOUT=$2
      shift 2
      ;;
    --timeout=*)
      TIMEOUT=${1#*=}
      shift
      ;;
    --keep)
      KEEP=1
      shift
      ;;
    --list)
      LIST=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

case "$LIMIT" in
  ''|*[!0-9]*) echo "cannot measure: --limit must be a non-negative integer" >&2; exit 2 ;;
esac
case "$TIMEOUT" in
  ''|*[!0-9]*) echo "cannot measure: --timeout must be a positive integer" >&2; exit 2 ;;
esac
if [ "$TIMEOUT" -lt 1 ]; then
  echo "cannot measure: --timeout must be at least 1 second" >&2
  exit 2
fi

# --- preconditions ----------------------------------------------------------

if ! command -v jq >/dev/null 2>&1; then
  echo "cannot measure: jq is not on PATH" >&2
  exit 2
fi
if [ ! -f "$CASES" ]; then
  echo "cannot measure: cases file not found at $CASES" >&2
  exit 2
fi
if ! jq -e 'type == "array" and length > 0 and all(.[]; (.id|type=="string") and (.prompt|type=="string") and (.expect|type=="array") and all(.expect[]; type=="string"))' "$CASES" >/dev/null 2>&1; then
  echo "cannot measure: $CASES is not a non-empty array of {id, prompt, expect} cases" >&2
  exit 2
fi

if [ "$LIST" -eq 1 ]; then
  jq -r '.[] | "\(.id)\t[\(.expect|join(","))]"' "$CASES"
  exit 0
fi

if [ -n "$FILTERS" ]; then
  while IFS= read -r want; do
    [ -n "$want" ] || continue
    if [ "$(jq -r --arg id "$want" '[.[] | select(.id == $id)] | length' "$CASES")" -eq 0 ]; then
      echo "cannot measure: unknown case '$want' (see --list)" >&2
      exit 2
    fi
  done <<< "$FILTERS"
fi

if ! command -v "$AGENT" >/dev/null 2>&1; then
  echo "cannot measure: agent CLI '$AGENT' is not on PATH (set VIBE_EVAL_AGENT)" >&2
  exit 2
fi
if ! command -v git >/dev/null 2>&1; then
  echo "cannot measure: git is not on PATH" >&2
  exit 2
fi

TIMEOUT_BIN=""
if command -v timeout >/dev/null 2>&1; then
  TIMEOUT_BIN=timeout
elif command -v gtimeout >/dev/null 2>&1; then
  TIMEOUT_BIN=gtimeout
else
  echo "cannot measure: no timeout(1) on PATH (GNU coreutils; on macOS: brew install coreutils)" >&2
  exit 2
fi

WORK=$(mktemp -d "${TMPDIR:-/tmp}/vibe-activation.XXXXXX")
cleanup() {
  if [ "$KEEP" -eq 1 ]; then
    printf 'kept: %s\n' "$WORK" >&2
  else
    rm -rf "$WORK"
  fi
}
trap cleanup EXIT INT TERM

# --- the vibe binary used for installation ---------------------------------

CACHE_ROOT=${VIBE_EVAL_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/vibe-activation}
CACHE_TARGET=$CACHE_ROOT/target

resolve_vibe() {
  local cand
  if [ -n "${VIBE_BIN:-}" ]; then
    if [ ! -x "$VIBE_BIN" ]; then
      echo "cannot measure: VIBE_BIN=$VIBE_BIN is not executable" >&2
      exit 2
    fi
    printf '%s\n' "$VIBE_BIN"
    return
  fi
  for cand in \
    "$ROOT/target/debug/vibe" \
    "${CARGO_TARGET_DIR:-$ROOT/target}/debug/vibe" \
    "$CACHE_TARGET/debug/vibe"; do
    if [ -x "$cand" ]; then
      printf '%s\n' "$cand"
      return
    fi
  done
  if command -v cargo >/dev/null 2>&1; then
    echo "building vibe from $ROOT into $CACHE_TARGET ..." >&2
    if CARGO_TARGET_DIR="$CACHE_TARGET" CARGO_PROFILE_DEV_DEBUG=0 \
      cargo build -p vibe --manifest-path "$ROOT/Cargo.toml" >"$WORK/build.log" 2>&1; then
      printf '%s\n' "$CACHE_TARGET/debug/vibe"
      return
    fi
    tail -20 "$WORK/build.log" >&2
    echo "cannot measure: cargo build -p vibe failed" >&2
    exit 2
  fi
  echo "cannot measure: no vibe binary; set VIBE_BIN or install a Rust toolchain" >&2
  exit 2
}

VIBE=$(resolve_vibe)
mkdir -p "$WORK/bin"
cp "$VIBE" "$WORK/bin/vibe"
chmod +x "$WORK/bin/vibe"
BIN=$WORK/bin/vibe

# --- sandbox home and opencode config --------------------------------------

SANDBOX_HOME=$WORK/home
mkdir -p "$SANDBOX_HOME/.config/opencode" "$SANDBOX_HOME/.agents/skills"

REAL_CONFIG=${OPENCODE_CONFIG:-$HOME/.config/opencode/opencode.json}
if [ ! -f "$REAL_CONFIG" ]; then
  echo "cannot measure: no opencode config at $REAL_CONFIG (set OPENCODE_CONFIG)" >&2
  exit 2
fi
if ! jq -e '.provider | type == "object" and length > 0' "$REAL_CONFIG" >/dev/null 2>&1; then
  echo "cannot measure: $REAL_CONFIG has no provider configuration" >&2
  exit 2
fi
if [ -z "$MODEL" ]; then
  MODEL_TYPE=$(jq -r '.model | type' "$REAL_CONFIG")
  if [ "$MODEL_TYPE" = "object" ]; then
    MODEL=$(jq -r '"\(.model.providerID)/\(.model.model)"' "$REAL_CONFIG")
  else
    MODEL=$(jq -r '.model // empty' "$REAL_CONFIG")
  fi
fi
if [ -z "$MODEL" ] || [ "$MODEL" = "null" ]; then
  echo "cannot measure: no model configured; set VIBE_EVAL_MODEL" >&2
  exit 2
fi
jq --arg model "$MODEL" '{
  "$schema": "https://opencode.ai/config.json",
  provider: .provider,
  model: $model,
  permission: {edit: "allow", bash: "allow", webfetch: "deny"}
}' "$REAL_CONFIG" >"$SANDBOX_HOME/.config/opencode/opencode.json"

STANDALONE=0
if "$AGENT" run --help 2>/dev/null | grep -F -- '--standalone' >/dev/null; then
  STANDALONE=1
fi

invoke_agent() {
  local prompt
  prompt=$1
  set -- run --format json --auto
  if [ "$STANDALONE" -eq 1 ]; then
    set -- run --standalone --format json --auto
  fi
  if [ -n "$MODEL" ]; then
    set -- "$@" --model "$MODEL"
  fi
  "$TIMEOUT_BIN" "$TIMEOUT" "$AGENT" "$@" "$prompt"
}

# --- install a fixture the way a user gets it ------------------------------

TEMPLATES=$WORK/templates
mkdir -p "$TEMPLATES"

install_template() {
  local name dst log
  name=$1
  dst=$TEMPLATES/$name
  if [ -d "$dst" ]; then
    return 0
  fi
  cp -R "$FIXTURES/$name" "$dst"
  git -C "$dst" init -q
  log=$TEMPLATES/$name.install.log
  if ! ( cd "$dst" && HOME="$SANDBOX_HOME" XDG_CONFIG_HOME="$SANDBOX_HOME/.config" \
    "$BIN" install --local --opencode --toolkit "$ROOT/.agents/skills" --no-plugins ) >"$log" 2>&1; then
    echo "cannot measure: vibe install failed in fixture '$name'" >&2
    tail -20 "$log" >&2
    exit 2
  fi
  if [ -f "$dst/.eval-state.json" ]; then
    mv "$dst/.eval-state.json" "$TEMPLATES/$name.state.json"
  fi
  if [ -f "$dst/.repos" ]; then
    while IFS= read -r sub; do
      [ -n "$sub" ] || continue
      git -C "$dst/$sub" init -q
      git -C "$dst/$sub" add -A
      git -C "$dst/$sub" -c user.name="activation eval" -c user.email="eval@example.invalid" \
        commit -qm baseline
    done <"$dst/.repos"
    rm -f "$dst/.repos"
  fi
}

# Skill ids are directory names; the name a host shows comes from frontmatter.
SKILL_MAP=$WORK/skill-map.tsv

build_skill_map() {
  local d id name
  : >"$SKILL_MAP"
  for d in "$SANDBOX_HOME"/.agents/skills/*/; do
    [ -f "$d/SKILL.md" ] || continue
    id=${d%/}
    id=${id##*/}
    name=$(awk -F': *' '/^name:/{print $2; exit}' "$d/SKILL.md" | tr -d '"')
    [ -n "$name" ] || name=$id
    printf '%s\t%s\n' "$id" "$name" >>"$SKILL_MAP"
  done
  if [ ! -s "$SKILL_MAP" ]; then
    echo "cannot measure: vibe install produced no skills in $SANDBOX_HOME/.agents/skills" >&2
    exit 2
  fi
}

map_id() {
  local id
  id=${1##*/}
  awk -F'\t' -v id="$id" '$1 == id {print $2; found=1} END {if (!found) print id}' "$SKILL_MAP"
}

add_saw() {
  local name
  name=$1
  [ -n "$name" ] || return 0
  case " $SAW " in
    *" $name "*) return 0 ;;
  esac
  SAW="$SAW $name"
}

has_saw() {
  case " $SAW " in
    *" $1 "*) return 0 ;;
  esac
  return 1
}

# Every skill the agent loaded: the skill tool's id, a read of <dir>/SKILL.md,
# or the <skill_content name="..."> marker in a tool result. The list of
# available skills in the prompt is never a tool event, so it cannot match.
activation_events() {
  jq -r '
    select(.type == "tool_use") | .part | select(.type == "tool") |
    if ((.tool | ascii_downcase) == "skill") then
      "id\t" + ((.state.input.id // .state.input.name // "") | tostring)
    elif ((.tool | ascii_downcase) == "read") then
      "path\t" + ((.state.input.filePath // .state.input.path // "") | tostring)
    else empty end
  ' "$1"
  jq -r 'select(.type == "tool_use") | (.part.state.output // "")' "$1" \
    | grep -o '<skill_content name="[^"]*"' \
    | sed 's/.*name="//; s/"$//' \
    | sed 's/^/name\t/' || true
}

# --- run the selected cases ------------------------------------------------

TOTAL=0
PASSED=0
UNMEASURED=0
SECONDS=0
TOTAL_TOKENS=0
COSTS=$WORK/costs.txt
: >"$COSTS"

index=0
case_count=$(jq 'length' "$CASES")
while [ "$index" -lt "$case_count" ]; do
  if [ "$LIMIT" -gt 0 ] && [ "$TOTAL" -ge "$LIMIT" ]; then
    break
  fi

  id=$(jq -r ".[$index].id" "$CASES")
  index=$((index + 1))

  if [ -n "$FILTERS" ]; then
    case $'\n'"$FILTERS" in
      *$'\n'"$id"$'\n'*) ;;
      *) continue ;;
    esac
  fi

  prompt=$(jq -r ".[$index - 1].prompt" "$CASES")
  expect=$(jq -r ".[$index - 1].expect | join(\",\")" "$CASES")
  fixture=$(jq -r ".[$index - 1].fixture // \"api\"" "$CASES")
  overlay=$(jq -r ".[$index - 1].overlay // empty" "$CASES")

  TOTAL=$((TOTAL + 1))

  if [ ! -d "$FIXTURES/$fixture" ]; then
    echo "cannot measure: fixture '$fixture' for case '$id' does not exist" >&2
    exit 2
  fi
  install_template "$fixture"
  build_skill_map

  missing=""
  if [ -n "$expect" ]; then
    for name in ${expect//,/ }; do
      if ! awk -F'\t' -v n="$name" '$2 == n {found=1} END {exit !found}' "$SKILL_MAP"; then
        missing="$missing $name"
      fi
    done
  fi
  if [ -n "$missing" ]; then
    UNMEASURED=$((UNMEASURED + 1))
    printf 'UNMEASURED %s: expected [%s] saw [] (not installed:%s)\n' "$id" "$expect" "$missing"
    continue
  fi

  case_dir=$WORK/runs/$id
  mkdir -p "$case_dir"
  cp -R "$TEMPLATES/$fixture" "$case_dir/repo"

  if ! ( cd "$case_dir/repo" \
    && git add -A \
    && git -c user.name="activation eval" -c user.email="eval@example.invalid" \
      commit -qm baseline ) >"$case_dir/git.log" 2>&1; then
    echo "cannot measure: cannot prepare a git baseline for case '$id'" >&2
    tail -10 "$case_dir/git.log" >&2
    exit 2
  fi

  if [ -n "$overlay" ]; then
    if [ ! -d "$OVERLAYS/$overlay" ]; then
      echo "cannot measure: overlay '$overlay' for case '$id' does not exist" >&2
      exit 2
    fi
    cp -R "$OVERLAYS/$overlay/." "$case_dir/repo/"
  fi

  if [ -f "$TEMPLATES/$fixture.state.json" ]; then
    mkdir -p "$case_dir/repo/.vibe/run/flow"
    cp "$TEMPLATES/$fixture.state.json" "$case_dir/repo/.vibe/run/flow/state.json"
  fi

  transcript=$case_dir/transcript.jsonl
  stderr=$case_dir/stderr.log
  rc=0
  if ! ( cd "$case_dir/repo" \
    && HOME="$SANDBOX_HOME" XDG_CONFIG_HOME="$SANDBOX_HOME/.config" \
      invoke_agent "$prompt" ) >"$transcript" 2>"$stderr"; then
    rc=$?
  fi

  if [ "$rc" -eq 124 ]; then
    UNMEASURED=$((UNMEASURED + 1))
    printf 'UNMEASURED %s: expected [%s] saw [] (timed out after %ss)\n' "$id" "$expect" "$TIMEOUT"
    continue
  fi
  if [ "$rc" -ne 0 ]; then
    reason=$(tail -n 1 "$stderr" 2>/dev/null || true)
    UNMEASURED=$((UNMEASURED + 1))
    printf 'UNMEASURED %s: expected [%s] saw [] (agent exited %s: %s)\n' "$id" "$expect" "$rc" "$reason"
    continue
  fi
  if [ ! -s "$transcript" ]; then
    UNMEASURED=$((UNMEASURED + 1))
    printf 'UNMEASURED %s: expected [%s] saw [] (the agent printed no transcript)\n' "$id" "$expect"
    continue
  fi
  if ! jq -e -s 'length > 0 and all(.[]; type == "object")' "$transcript" >/dev/null 2>&1; then
    UNMEASURED=$((UNMEASURED + 1))
    printf 'UNMEASURED %s: expected [%s] saw [] (transcript is not the JSON event stream)\n' "$id" "$expect"
    continue
  fi
  error_message=$(jq -r 'select(.type == "error") | (.error.data.message // .error.name // .message // "error")' "$transcript" | sed -n '1p')
  if [ -n "$error_message" ]; then
    UNMEASURED=$((UNMEASURED + 1))
    printf 'UNMEASURED %s: expected [%s] saw [] (agent error: %s)\n' "$id" "$expect" "$error_message"
    continue
  fi
  if [ "$(jq -r 'select(.type == "text" or .type == "tool_use") | .type' "$transcript" | wc -l)" -eq 0 ]; then
    UNMEASURED=$((UNMEASURED + 1))
    printf 'UNMEASURED %s: expected [%s] saw [] (transcript has no agent output)\n' "$id" "$expect"
    continue
  fi

  SAW=""
  activation_events "$transcript" >"$case_dir/activation.tsv"
  while IFS=$'\t' read -r kind value; do
    case "$kind" in
      id|path)
        if [ "$kind" = "path" ]; then
          case "$value" in
            */SKILL.md) add_saw "$(map_id "$value")" ;;
          esac
        else
          add_saw "$(map_id "$value")"
        fi
        ;;
      name)
        add_saw "$value"
        ;;
    esac
  done <"$case_dir/activation.tsv"

  saw_csv=$(printf '%s' "$SAW" | sed 's/^ //; s/ /,/g')
  ok=1
  if [ -n "$expect" ]; then
    for name in ${expect//,/ }; do
      if ! has_saw "$name"; then
        ok=0
      fi
    done
  elif [ -n "$SAW" ]; then
    ok=0
  fi

  case_tokens=$(jq -s '[.[] | select(.type == "step_finish") | ((.part.tokens.input // 0) + (.part.tokens.output // 0))] | add // 0' "$transcript")
  TOTAL_TOKENS=$((TOTAL_TOKENS + case_tokens))
  jq -s '[.[] | select(.type == "step_finish") | (.part.cost // 0)] | add // 0' "$transcript" >>"$COSTS"

  if [ "$ok" -eq 1 ]; then
    PASSED=$((PASSED + 1))
    printf 'PASS %s: expected [%s] saw [%s]\n' "$id" "$expect" "$saw_csv"
  else
    printf 'FAIL %s: expected [%s] saw [%s]\n' "$id" "$expect" "$saw_csv"
  fi
done

if [ "$TOTAL" -eq 0 ]; then
  echo "cannot measure: no cases selected" >&2
  exit 2
fi

COST=$(awk '{sum += $1} END {printf "%.4f", sum}' "$COSTS")
printf '\nrun: %d case(s), %ds, %d tokens, $%s, model %s\n' "$TOTAL" "$SECONDS" "$TOTAL_TOKENS" "$COST" "$MODEL"
printf '\xe2\x86\x92 %d/%d cases activated the expected skills\n' "$PASSED" "$TOTAL"

if [ "$PASSED" -ne "$TOTAL" ]; then
  exit 1
fi
