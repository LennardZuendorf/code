#!/usr/bin/env bash
# ─────────────────────────────────────────────────────────────────────────────
# SHIPPED no-node FALLBACK. The frozen original lives at
# oracles/bash/flow/hooks-fallback/stop-gate.sh (pinned by
# oracles/MANIFEST.sha256) and is the parity oracle; this file is not.
#
# It began as a verbatim copy of the pre-port bash hook, restored from git `main`
# (blob f5ded4a723d372da7fab1f10c37380382d1d484f) after js-core/7 replaced the
# real hook with a Node shim IN PLACE. `.claude/hooks/stop-gate.sh` execs it when
# node is absent, the engine is missing, or the engine exits an unexpected code,
# so a node-less target keeps the Stop gate's evidence tooth instead of losing it.
#
# review-hardening/10 forked it from the oracle: the staleness scan reads
# `git status --porcelain -z -- .` scoped to the project, like the engine
# (flow/engine/commands/hook.mjs). flow/engine/tests/parity.test.mjs runs the
# engine, this file and the frozen oracle side by side; where the oracle is wrong
# the divergence is pinned there as a KNOWN DIVERGENCE with its reason.
# ─────────────────────────────────────────────────────────────────────────────
# stop-gate.sh — vibe flow gate hook (platform-adapters/3 + flow-mvp/9).
#
# Event: Stop. End-of-turn smell checks over the flow state. Predicates are
# WARN-ONLY (print to stderr, exit 0) EXCEPT the one promoted tooth: in a
# *.verify state the evidence receipt is required, so a missing or stale receipt
# BLOCKS the stop (exit 2). Promote further predicates only after dogfooding
# proves they are crossed by accident, not on purpose ("earn the teeth").
#
# Thin shell: state comes from .agents/skills/vibe/scripts/detect-context.sh snapshot;
# no flow policy is duplicated here.
#
# Warnings relay: warn-only smells print to stderr (exit 0), which Claude Code
# never surfaces to the model. So each warn is also appended to
# .agents/skills/vibe/warnings.log; the UserPromptSubmit inject hook drains that
# log to stdout (injected into context) next turn, then truncates it. The one
# blocking tooth (missing/stale receipt) still uses exit 2, which IS model-visible.
#
# jq-optional (review-fix): the one blocking tooth must fire with or WITHOUT jq —
# docs call it a hard block, so it cannot silently vanish on a jq-less target.
# Without jq the state/feature come from the flat machine-written cursor via the
# same sed fallback detect-context.sh uses, and stop_hook_active is read from
# stdin with sed. The receipt existence/staleness logic is already file + git
# based (no jq), so the block is byte-for-byte identical either way. Only the
# warn-only nudge that needs the machine's `next` array is skipped without jq.
# The review binding (vibe-review/11, review_binding_check) is pure bash too.
#
# Graceful degrade (R9): missing detect-context.sh / unreadable cursor -> the
# affected check is skipped and the hook exits 0. stop_hook_active passes through
# (no block loops). Outside *.verify the hook is warn-only, exactly as before. An
# unwritable relay log never fails the hook.

set -euo pipefail

STDIN="$(cat 2>/dev/null || true)"   # capture stdin (stop_hook_active lives here)

# 0: regular entry (readable unless metadata mode); 1: absent; 2: invalid chain.
# Check each parent before interpreting a failed child probe as absence.
# Keep this body identical to the standalone permanent Stop classifier.
runtime_cursor_status() {
  local target="$1" access="${2:-read}" current=/ rest part
  [[ "$target" == /* ]] || target="$PWD/$target"
  rest="${target#/}"
  [[ -d "$current" && -x "$current" ]] || return 2
  while [[ "$rest" == */* ]]; do
    part="${rest%%/*}"; rest="${rest#*/}"
    [[ -n "$part" ]] || continue
    current="${current%/}/$part"
    if [[ -e "$current" || -L "$current" ]]; then
      [[ -d "$current" && -x "$current" ]] || return 2
    else
      return 1
    fi
  done
  current="${current%/}/$rest"
  if [[ -e "$current" || -L "$current" ]]; then
    [[ -f "$current" ]] || return 2
    [[ "$access" == metadata || -r "$current" ]] || return 2
    return 0
  fi
  return 1
}

ROOT="${CLAUDE_PROJECT_DIR:-$PWD}"
DETECT="$ROOT/.agents/skills/vibe/scripts/detect-context.sh"
[[ -f "$DETECT" ]] || DETECT="$ROOT/.agents/skills/flow/scripts/detect-context.sh"
STATE_FILE="$ROOT/.vibe/run/flow/state.json"
cursor_status=0
runtime_cursor_status "$STATE_FILE" || cursor_status=$?
if [[ "$cursor_status" == 1 ]]; then
  STATE_FILE="$ROOT/.agents/skills/vibe/state.json"
  cursor_status=0
  runtime_cursor_status "$STATE_FILE" || cursor_status=$?
fi
if [[ "$cursor_status" == 2 ]]; then
  printf 'vibe-gate: cursor present but invalid; skipping checks: %s\n' "$STATE_FILE" >&2
  exit 0
fi
EVID_REL=".agents/skills/vibe/evidence"
WARN_LOG="$ROOT/.agents/skills/vibe/warnings.log"

have_jq() { command -v jq >/dev/null 2>&1; }

# Re-entry guard: a Stop hook that already fired must not block again (Claude sets
# stop_hook_active on the re-invocation), or the block would loop forever. Read it
# jq-first, else sed over the flat stdin JSON.
if have_jq; then
  STOP_ACTIVE="$(printf '%s' "$STDIN" | jq -r '.stop_hook_active // false' 2>/dev/null || echo false)"
else
  # Portable BRE: BSD sed (macOS) has no \| alternation, so match only the true case.
  STOP_ACTIVE="$(printf '%s' "$STDIN" | sed -n 's/.*"stop_hook_active"[[:space:]]*:[[:space:]]*true.*/true/p' | head -n1)"
  [[ -n "$STOP_ACTIVE" ]] || STOP_ACTIVE=false
fi
[[ "$STOP_ACTIVE" == "true" ]] && exit 0

[[ -f "$DETECT" ]] || exit 0

# State + feature resolution, jq-optional. With jq, take the detect-context.sh
# snapshot (also carries the machine `next` for the warn-only nudge). Without jq,
# read the flat cursor directly with the shared sed fallback — the blocking tooth
# needs STATE + FEATURE only, so NEXT is left empty (its predicate is warn-only).
if have_jq; then
  SNAP="$(bash "$DETECT" snapshot 2>/dev/null || echo '{}')"
  STATE="$(printf '%s' "$SNAP" | jq -r '.state // "idle"' 2>/dev/null || echo idle)"
  NEXT="$(printf '%s' "$SNAP" | jq -r '(.next // []) | join(", ")' 2>/dev/null || echo "")"
  FEATURE="$(printf '%s' "$SNAP" | jq -r '.feature // empty' 2>/dev/null || echo "")"
else
  STATE=idle; NEXT=""; FEATURE=""
  if [[ -f "$STATE_FILE" ]]; then
    _flow="$(sed -n 's/.*"flow"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$STATE_FILE" | head -n1)"
    _phase="$(sed -n 's/.*"phase"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$STATE_FILE" | head -n1)"
    FEATURE="$(sed -n 's/.*"feature"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$STATE_FILE" | head -n1)"
    [[ -n "$_flow" && "$_flow" != "null" ]] || _flow=idle
    [[ -n "$_phase" && "$_phase" != "null" ]] || _phase=idle
    if [[ "$_flow" == "$_phase" ]]; then STATE="$_flow"; else STATE="$_flow.$_phase"; fi
  fi
fi

# warn — print a warn-only smell to stderr AND queue it to the warnings relay so
# the inject hook can surface it to the model next turn. An unwritable log or a
# missing vibe dir is a silent no-op (never fail the hook).
warn() {
  echo "vibe-gate: $1" >&2
  local dir="$ROOT/.agents/skills/vibe"
  [[ -d "$dir" ]] || return 0
  printf 'gate: %s\n' "$1" >> "$WARN_LOG" 2>/dev/null || true
}

# Escape backslash and every C0/DEL byte so values cannot inject diagnostic lines.
diagnostic_value() {
  local value="$1" out="" ch code i
  local LC_ALL=C
  for ((i=0; i<${#value}; i++)); do
    ch="${value:i:1}"
    printf -v code '%d' "'$ch"
    code=$((code & 255)) # Bash 3.2 printf reports high bytes as signed values.
    if [[ "$ch" == \\ ]]; then out+="\\\\"
    elif [[ "$code" -lt 32 || "$code" -eq 127 ]]; then printf -v ch '\\x%02x' "$code"; out+="$ch"
    else out+="$ch"; fi
  done
  printf '%s' "$out"
}

REVIEW_RERUN="  re-run the review with: vibe-flow review --record"
ABORT_LINE="  not verifying? abort with: bash .agents/skills/vibe/scripts/set-state.sh idle"

# read_frontmatter <receipt> — the receipt's frontmatter body into FRONT_LINES:
# line 1 is exactly `---` and a later line among the first 32 is exactly `---`.
# Status 1 when there is none (or the receipt cannot be read). `read` drops
# NUL bytes, so the Rust and JS twins drop them too. Pure bash: the no-jq
# PATH farms carry no `tr` or `wc`.
read_frontmatter() {
  local n=0 l
  FRONT_LINES=()
  [[ -r "$1" ]] || return 1
  while IFS= read -r l || [[ -n "$l" ]]; do
    n=$((n + 1))
    [[ "$n" -le 32 ]] || return 1
    if [[ "$n" == 1 ]]; then
      [[ "$l" == "---" ]] || return 1
      continue
    fi
    [[ "$l" == "---" ]] && return 0
    FRONT_LINES+=("$l")
  done < "$1"
  return 1
}

# front_value <key> — prints the first `<key>:` line's value from FRONT_LINES,
# trimmed of spaces and tabs. Status 1 when no line has the key.
front_value() {
  local LC_ALL=C prefix="$1:" l v
  for l in ${FRONT_LINES[@]+"${FRONT_LINES[@]}"}; do
    [[ "$l" == "$prefix"* ]] || continue
    v="${l#"$prefix"}"
    while [[ "$v" == [[:blank:]]* ]]; do v="${v#?}"; done
    while [[ "$v" == *[[:blank:]] ]]; do v="${v%?}"; done
    printf '%s' "$v"
    return 0
  done
  return 1
}

# shown_front <present 0|1> <value> — a receipt value as a mismatch line shows
# it: printable ASCII only, so the three twins print the same bytes.
shown_front() {
  local LC_ALL=C
  if [[ "$1" != 0 ]]; then printf '(none)'; return 0; fi
  case "$2" in
    *[!\ -~]*) printf '(unprintable)' ;;
    *) printf "'%s'" "$(diagnostic_value "$2")" ;;
  esac
}

# review_binding_check <receipt> — predicate 2, review half (vibe-review/11).
# Runs only after the receipt rule passed. Twin of review_binding_check in
# crates/vibe-flow/src/hook.rs and reviewBindingCheck in
# flow/engine/commands/hook.mjs: same rules, same bytes, and no jq. A receipt
# with no `run:` key keeps the receipt rule alone. A bound receipt passes only
# when reviews/<run>/verdict.json exists, is the one-line record, agrees on
# verdict and candidate, and the verdict is `passed`. A store that exists but
# cannot be read warns and falls back to the receipt rule. Status 1 = blocked.
review_binding_check() {
  local LC_ALL=C receipt="$1" run vfile vstatus=0 record has_nul body verdict candidate
  local fv="" fc="" fv_ok=1 fc_ok=1 route shown
  local run_re='^rev-[0-9a-f]{12}-[0-9]+$'
  local record_re='^\{"verdict":"(passed|gaps_found|human_needed)","candidate":"(git-object:[0-9a-f]{40,64})"\}$'
  read_frontmatter "$receipt" || return 0
  run="$(front_value run)" || return 0
  shown="$(diagnostic_value "$receipt")"
  if [[ ! "$run" =~ $run_re ]]; then
    {
      echo "vibe-gate: BLOCKED — the evidence receipt names an invalid review run id."
      echo "  receipt: $shown"
      echo "  run: must match rev-<12 hex>-<number>"
      echo "$REVIEW_RERUN"
      echo "$ABORT_LINE"
    } >&2
    return 1
  fi
  vfile="$ROOT/.vibe/run/flow/reviews/$run/verdict.json"
  runtime_cursor_status "$vfile" || vstatus=$?
  if [[ "$vstatus" == 1 ]]; then
    {
      echo "vibe-gate: BLOCKED — the evidence receipt is bound to a review run that does not exist."
      echo "  receipt: $shown"
      echo "  run: $run"
      echo "  missing: $(diagnostic_value "$vfile")"
      echo "$REVIEW_RERUN"
      echo "$ABORT_LINE"
    } >&2
    return 1
  fi
  if [[ "$vstatus" != 0 ]]; then
    warn "review run $run: verdict.json could not be read — applying the receipt rule only. (warn-only)"
    return 0
  fi
  # `read -d ''` stops at the first NUL and then succeeds: a NUL in the record
  # is malformed. At end of file it fails and the record is the whole file.
  record=""; has_nul=0
  IFS= read -r -d '' record < "$vfile" 2>/dev/null && has_nul=1
  body="${record%$'\n'}"
  if [[ "$has_nul" != 0 || "$record" != *$'\n' || "$body" == *$'\n'* || ! "$body" =~ $record_re ]]; then
    {
      echo "vibe-gate: BLOCKED — the review run's verdict.json is not the one-line record a review writes."
      echo "  receipt: $shown"
      echo "  run: $run"
      echo "  verdict file: $(diagnostic_value "$vfile")"
      echo "$REVIEW_RERUN"
      echo "$ABORT_LINE"
    } >&2
    return 1
  fi
  verdict="${BASH_REMATCH[1]}"
  candidate="${BASH_REMATCH[2]}"
  if fv="$(front_value verdict)"; then fv_ok=0; fi
  if fc="$(front_value candidate)"; then fc_ok=0; fi
  if [[ "$fv_ok" != 0 || "$fv" != "$verdict" || "$fc_ok" != 0 || "$fc" != "$candidate" ]]; then
    {
      echo "vibe-gate: BLOCKED — the evidence receipt does not match its review run."
      echo "  receipt: $shown"
      echo "  run: $run"
      if [[ "$fv_ok" != 0 || "$fv" != "$verdict" ]]; then
        echo "  verdict: receipt $(shown_front "$fv_ok" "$fv") | run '$verdict'"
      fi
      if [[ "$fc_ok" != 0 || "$fc" != "$candidate" ]]; then
        echo "  candidate: receipt $(shown_front "$fc_ok" "$fc") | run '$candidate'"
      fi
      echo "$REVIEW_RERUN"
      echo "$ABORT_LINE"
    } >&2
    return 1
  fi
  if [[ "$verdict" != passed ]]; then
    route=feature.impl
    [[ "$STATE" == quick.verify ]] && route=quick.fix
    {
      echo "vibe-gate: BLOCKED — the review verdict is $verdict, not passed."
      echo "  receipt: $shown"
      echo "  run: $run"
      echo "  route the findings back with set-state.sh $route and fix them, or re-run the review with: vibe-flow review --record"
      echo "$ABORT_LINE"
    } >&2
    return 1
  fi
  return 0
}

git_changed() {
  command -v git >/dev/null 2>&1 || return 1
  git -C "$ROOT" rev-parse --is-inside-work-tree >/dev/null 2>&1 || return 1
  git -C "$ROOT" status --porcelain 2>/dev/null
}

# git_changed_z — the staleness scan's read (review-hardening/10): NUL-terminated
# records with raw path bytes, scoped to the project with `-- .`. Paths are still
# toplevel-relative; the caller strips the project's `rev-parse --show-prefix`.
# Read it through process substitution and `read -d ''`, never `$(...)`, which
# drops NULs.
git_changed_z() {
  command -v git >/dev/null 2>&1 || return 1
  git -C "$ROOT" rev-parse --is-inside-work-tree >/dev/null 2>&1 || return 1
  git -C "$ROOT" status --porcelain -z -- . 2>/dev/null
}

# Predicate 1 — impl touched src/** but no tests/**.  (warn-only)
# TODO(earn-the-teeth): promote to blocking once dogfood shows it only fires on
# genuine TDD misses, never on doc-only or refactor turns.
if [[ "$STATE" == "feature.impl" || "$STATE" == "quick.fix" ]]; then
  CH="$(git_changed || true)"
  if [[ -n "$CH" ]]; then
    if grep -qE '(^|/)src/' <<<"$CH" && ! grep -qE '(^|/)tests?/' <<<"$CH"; then
      warn "in $STATE, src changed with no test changes — TDD expects a reproducing/covering test. (warn-only)"
    fi
  fi
fi

# Predicate 2 (PROMOTED, flow-mvp/9) — a *.verify state requires a fresh evidence
# receipt before "done". This is the one blocking tooth; every other predicate is
# warn-only. Fixed receipt names under $ROOT/.agents/skills/vibe/evidence/:
# feature-<feature>.md for feature.verify, quick.md for quick.verify.
if [[ "$STATE" == "feature.verify" || "$STATE" == "quick.verify" ]]; then
  receipt=""; receipt_name=""
  case "$STATE" in
    feature.verify)
      if [[ -n "$FEATURE" ]]; then
        receipt_name="feature-$FEATURE.md"
        receipt="$ROOT/$EVID_REL/$receipt_name"
      else
        # Cursor names no feature -> the receipt path is ambiguous; degrade to
        # warn-only rather than block on ambiguity.
        warn "in feature.verify but the cursor names no feature — cannot resolve the evidence receipt; skipping the gate. (warn-only)"
      fi
      ;;
    quick.verify)
      receipt_name="quick.md"
      receipt="$ROOT/$EVID_REL/$receipt_name"
      ;;
  esac

  if [[ -n "$receipt" ]]; then
    current="$ROOT/.vibe/run/flow/evidence/$receipt_name"
    receipt_status=0
    runtime_cursor_status "$current" metadata || receipt_status=$?
    if [[ "$receipt_status" != 1 || ( ! -e "$receipt" && -d "$ROOT/.vibe/run/flow" ) ]]; then receipt="$current"; fi
    if [[ ! -f "$receipt" ]]; then
      {
        echo "vibe-gate: BLOCKED — $STATE needs an evidence receipt before 'done'."
        echo "  expected: $(diagnostic_value "$receipt")"
        echo "  it must record the commands you ran and their observed output (per unit ID for a feature)."
        echo "  not verifying? abort with: bash .agents/skills/vibe/scripts/set-state.sh idle"
      } >&2
      exit 2
    fi
    # Receipt present. Staleness is git-derived: any changed path of the project
    # (git status --porcelain -z, both columns) whose mtime is newer than the
    # receipt means the receipt no longer reflects the tree. No git or a clean
    # tree -> existence-only (pass). This harness's own runtime files are
    # excluded: the evidence dir (a receipt is always newer than the tree it
    # describes), the inject marker and the warnings relay log — the same three
    # paths as the engine's isOwnRuntimeState().
    # `-z` keeps a space, a non-ASCII byte or a newline in a name intact (plain
    # porcelain C-quotes them and the -e probe missed). A rename or copy record
    # carries a second field, the origin, after the new path; it is skipped
    # whatever the record is, or every later record is read one field off.
    # Paths are toplevel-relative, so the project's prefix is stripped and an
    # entry outside it is dropped: a project below the git root is gated too.
    # When the outer repo tracks nothing of the project, git reports it as one
    # `?? <prefix>` record and the strip leaves an empty path; that record is
    # the project directory itself, so it is compared and named as `.`.
    # Still fail-OPEN where the engine is not: no `-uall`, so a wholly-untracked
    # directory (the project included) is one row and only its own mtime is
    # compared, which an in-place edit of a file inside it does not move; and a
    # path that cannot be stat'ed (a symlink loop, ELOOP; a file in a directory
    # it may not search, EACCES) fails -e and is skipped rather than blocking.
    # The engine blocks on both, and also on a name git printed in bytes that
    # are not UTF-8 (it decodes them to U+FFFD), which this file reads raw and
    # judges by mtime. Each is pinned in parity.test.mjs as KNOWN DIVERGENCE
    # (STAT ERROR), review-hardening/9.
    stale=""
    prefix="$(git -C "$ROOT" rev-parse --show-prefix 2>/dev/null || true)"
    skip_origin=0
    while IFS= read -r -d '' rec; do
      if [[ "$skip_origin" == 1 ]]; then skip_origin=0; continue; fi
      [[ -n "$rec" ]] || continue
      xy="${rec:0:2}"
      path="${rec:3}"
      case "$xy" in *R*|*C*) skip_origin=1 ;; esac          # origin field follows
      case "$xy" in *D*) continue ;; esac                    # skip deletions
      if [[ -n "$prefix" ]]; then
        case "$path" in
        .vibe/run/*) continue ;;
          "$prefix"*) path="${path#"$prefix"}" ;;
          *) continue ;;                                     # outside the project
        esac
        [[ -n "$path" ]] || path=.                           # the project dir itself
      fi
      case "$path" in
        .vibe/run/*) continue ;;
        "$EVID_REL"/*|.vibe/last-inject|.agents/skills/vibe/warnings.log) continue ;;
      esac
      f="$ROOT/$path"
      if [[ -e "$f" && "$f" -nt "$receipt" ]]; then
        stale="$path"
        break
      fi
    done < <(git_changed_z || true)
    if [[ -n "$stale" ]]; then
      {
        echo "vibe-gate: BLOCKED — the evidence receipt is stale."
        echo "  receipt: $(diagnostic_value "$receipt")"
        echo "  changed after it was written: $(diagnostic_value "$stale")"
        echo "  re-run verification and rewrite the receipt with fresh commands + output."
        echo "  not verifying? abort with: bash .agents/skills/vibe/scripts/set-state.sh idle"
      } >&2
      exit 2
    fi
    review_binding_check "$receipt" || exit 2
  fi
fi

# Predicate 3 — stuck phase / forgotten set-state.sh.  (warn-only)
# TODO(earn-the-teeth): needs a turn counter, which the cursor deliberately omits
# (prompt-cache discipline). Surface the next legal states as a nudge for now.
if [[ "$STATE" != "idle" && -n "$NEXT" ]]; then
  warn "still in $STATE — when this phase's exit is met, advance with set-state.sh (next: $NEXT). (warn-only)"
fi

exit 0
