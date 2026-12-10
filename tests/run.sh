#!/usr/bin/env bash
# tests/run.sh — combined test runner: spec + flow + adapters + hookshim + engine + oracles + contracts + literals + skills + bootstrap + release + homebrew + brew-install suites, plus live vibe-spec checks.
#
# This is a reporter/aggregator: it runs ALL suites even when one fails, prints a
# per-suite PASS/FAIL line plus a final summary, and exits non-zero if any suite
# failed. Pure bash; no bats.
#
# Usage: bash tests/run.sh
# Exit 0 = every suite passed; 1 = at least one suite failed.
#
# Bash-3.2 compatible (js-core/8): stock macOS ships bash 3.2, which has no
# `declare -A` — two parallel INDEXED arrays are used instead, kept in
# lockstep by position (SUITE_INTERPRETERS[i]/SUITE_SCRIPTS[i]/SUITE_NAMES[i]
# all describe the SAME suite). Do not reorder one without the other two.

# -e is deliberately absent: this is a reporter/aggregator (see contract
# above) that MUST keep running every remaining suite after one fails, then
# exit non-zero as a summary. `errexit` would abort at the first failing
# suite and break that contract.
set -uo pipefail

# Repo root by upward marker search (docs/spec / .spec / .git) — depth- and symlink-agnostic: # literal
# resolves the physical path so real and symlinked invocations converge.
_find_repo_root() {
  local d; d="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
  while [[ "$d" != "/" ]]; do
    [[ -d "$d/docs/spec" || -d "$d/.spec" || -e "$d/.git" ]] && { printf '%s\n' "$d"; return 0; } # literal
    d="$(dirname "$d")"
  done
  return 1
}
ROOT="$(_find_repo_root)" || { echo "cannot locate repo root (docs/spec/.spec/.git)" >&2; exit 1; } # literal

# The whole tree must run on the interpreter THIS script was started with.
# The macOS CI leg invokes `/bin/bash tests/run.sh` precisely to exercise stock
# bash 3.2 — but dispatching sub-suites through a PATH-resolved `bash` handed
# them whatever the runner's PATH points at (GitHub's macOS images also carry a
# Homebrew bash 5), so the one leg built to catch a bash-3.2 regression ran the
# three bash suites under a shell that cannot see one.
#
# Two halves, because the suites nest: (1) dispatch on $BASH explicitly, and
# (2) prepend a shim dir whose `bash` IS $BASH, so the ~200 nested
# `bash "$SOME_SCRIPT"` calls inside the suites (the hooks, the
# flow scripts) inherit the same shell instead of re-resolving through PATH.
SELF_BASH="${BASH:-}"
if [[ -z "$SELF_BASH" || "$SELF_BASH" != /* ]]; then
  SELF_BASH="$(command -v bash 2>/dev/null || true)"
fi
if [[ -z "$SELF_BASH" || ! -x "$SELF_BASH" ]]; then
  SELF_BASH=bash
else
  BASH_SHIM="$(mktemp -d 2>/dev/null || true)"
  if [[ -n "$BASH_SHIM" && -d "$BASH_SHIM" ]] && ln -s "$SELF_BASH" "$BASH_SHIM/bash" 2>/dev/null; then
    trap 'rm -rf "$BASH_SHIM"' EXIT
    PATH="$BASH_SHIM:$PATH"
    export PATH
  else
    echo "  note: could not shim 'bash' on PATH — nested calls may use a different shell" >&2
  fi
fi

# Suites live inside their monorepo half: spec/tests, flow/tests (with
# adapters folded under flow/tests/adapters), and the JS engine suite under
# flow/engine/tests. `engine` runs under `node`, not `bash` — everything else
# does — so interpreter is its own parallel array rather than assumed.
SUITE_NAMES=(spec flow adapters hookshim engine oracles contracts literals skills bootstrap release homebrew brew-install)
SUITE_INTERPRETERS=("$SELF_BASH" "$SELF_BASH" "$SELF_BASH" "$SELF_BASH" node "$SELF_BASH" "$SELF_BASH" "$SELF_BASH" "$SELF_BASH" "$SELF_BASH" "$SELF_BASH" "$SELF_BASH" "$SELF_BASH")
SUITE_SCRIPTS=(
  "spec/tests/run.sh"
  "flow/tests/run.sh"
  "flow/tests/adapters/run.sh"
  "flow/tests/hooks.sh"
  "flow/engine/tests/run.mjs"
  "tests/oracles/run.sh"
  "contracts/run.sh"
  "tests/literals/run.sh"
  "tests/skills/run.sh"
  "tests/install-bootstrap.sh"
  "tests/release-package.sh"
  "tests/release-homebrew.sh"
  "tests/check-brew-install.sh"
)

# CI shards (see .github/workflows/ci.yml). VIBE_SUITES is a space- or
# comma-separated subset of SUITE_NAMES; unset means "every suite", which is
# what a contributor runs locally and what the macOS bash-3.2 leg of the full
# set does.
#
# Two rules keep a shard from becoming an instrument that cannot fail:
#   1. an unknown name is a hard error (exit 2) — a typo must not select
#      nothing, run zero suites and exit 0;
#   2. a shard announces its selection in the header and says the cargo live
#      checks were skipped, because those have their own CI job. A shard's
#      green is a statement about its own suites, never about the whole gate.
# Copy the selection out and unset the variable before anything runs: the flow
# suite executes a miniature copy of THIS script (js-core/8's interpreter probe),
# and an inherited shard would silently turn that nested run into a partial one —
# measured: the probe's "all three bash suites dispatched" assertion drops to 2.
_SUITE_SELECT="${VIBE_SUITES:-}"
unset VIBE_SUITES
SHARDED=0
[[ -n "$_SUITE_SELECT" ]] && SHARDED=1

_in_selection() { # <suite>
  case " ${_SUITE_SELECT//,/ } " in
    *" $1 "*) return 0 ;;
  esac
  return 1
}

if [[ "$SHARDED" -eq 1 ]]; then
  for _want in ${_SUITE_SELECT//,/ }; do
    _known=0
    _k=0
    while [[ "$_k" -lt "${#SUITE_NAMES[@]}" ]]; do
      [[ "${SUITE_NAMES[$_k]}" == "$_want" ]] && _known=1
      _k=$((_k + 1))
    done
    if [[ "$_known" -eq 0 ]]; then
      echo "VIBE_SUITES: '$_want' is not a suite (known: ${SUITE_NAMES[*]:-})" >&2
      exit 2
    fi
  done
  echo "=== shard: ${_SUITE_SELECT} (of: ${SUITE_NAMES[*]:-}) ==="
  echo "=== cargo live checks are NOT part of a shard — the ci 'spec — validate' job runs them ==="
fi

overall=0
results=()

i=0
while [[ "$i" -lt "${#SUITE_NAMES[@]}" ]]; do
  suite="${SUITE_NAMES[$i]}"
  interpreter="${SUITE_INTERPRETERS[$i]}"
  script="${SUITE_SCRIPTS[$i]}"

  if [[ "$SHARDED" -eq 1 ]] && ! _in_selection "$suite"; then
    i=$((i + 1))
    continue
  fi
  _started=$SECONDS

  echo "########################################"
  echo "### suite: $suite"
  echo "########################################"

  if ! command -v "$interpreter" >/dev/null 2>&1; then
    echo "  '$interpreter' not found on PATH — cannot run this suite" >&2
    rc=127
  elif "$interpreter" "$ROOT/$script"; then
    rc=0
  else
    rc=$?
  fi

  _elapsed=$((SECONDS - _started))
  if [[ "$rc" -eq 0 ]]; then
    results+=("PASS  $suite (${_elapsed}s)")
  else
    results+=("FAIL  $suite (exit $rc, ${_elapsed}s)")
    overall=1
  fi
  echo ""

  i=$((i + 1))
done

# Live checks (P4-R17): this repo's own spec tree is checked by vibe-spec itself,
# on whichever root it sits (the bash scripts hard-code the legacy root).
run_live() { # <name> <command...>
  local name="$1"; shift
  echo "########################################"
  echo "### live: $name"
  echo "########################################"
  if (cd "$ROOT" && "$@"); then
    results+=("PASS  live: $name")
  else
    results+=("FAIL  live: $name (exit $?)")
    overall=1
  fi
  echo ""
}
if [[ "$SHARDED" -eq 1 ]]; then
  echo "  note: VIBE_SUITES is set — the live vibe-spec checks are skipped here;" >&2
  echo "        the ci 'spec — validate' job runs validate, check-drift and the migrate sweep" >&2
elif command -v cargo >/dev/null 2>&1; then
  run_live "vibe-spec validate" cargo run -q --locked -p vibe-spec -- validate --strict
  run_live "vibe-spec check-drift" cargo run -q --locked -p vibe-spec -- check-drift
else
  echo "  note: cargo not found on PATH — live vibe-spec checks skipped" >&2
fi

echo "========================================"
echo "=== combined test summary ==="
if [[ "$SHARDED" -eq 1 ]]; then
  echo "  shard: ${_SUITE_SELECT} (this is a subset — cargo live checks run in the ci 'spec — validate' job)"
fi
for line in ${results[@]+"${results[@]}"}; do
  echo "  $line"
done
if [[ "$overall" -eq 0 ]]; then
  if [[ "$SHARDED" -eq 1 ]]; then
    echo "=== ALL SHARD SUITES PASSED ==="
  else
    echo "=== ALL SUITES PASSED ==="
  fi
else
  echo "=== SUITE FAILURES DETECTED ==="
fi
echo "========================================"

exit "$overall"
