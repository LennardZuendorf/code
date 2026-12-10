#!/usr/bin/env bash
# tests/check-brew-install.sh — hermetic tests for scripts/check-brew-install.sh and the
# brew-install workflow that calls it. No Homebrew, no network: this pins the *shape* of the
# gate (it fires on a published release, on both hosts, derives the version from the tag, uses
# fully-qualified formula names, taps cold), while the gate itself is proven by real runs — the
# green leg on a release, and the mutation run recorded in the PR that pointed TAP_URL at a
# scratch tap carrying a broken cask.
#
# Usage: bash tests/check-brew-install.sh
# Exit 0 = every check passed; 1 = at least one failed.
# The `cond && pass || fail` reporting idiom is intentional: pass()/fail() always return 0.
# SC2016: the single-quoted patterns below match the gate's *source text*, not this shell.
# shellcheck disable=SC2015,SC2016
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
GATE="$ROOT/scripts/check-brew-install.sh"
WF="$ROOT/.github/workflows/brew-install.yml"

PASS=0
FAIL=0
pass() { echo "  PASS [$1] $2"; PASS=$((PASS + 1)); }
fail() { echo "  FAIL [$1] $2"; FAIL=$((FAIL + 1)); }
has() { [[ "$1" == *"$2"* ]]; }

echo "=== check-brew-install ==="

missing=0
for f in "$GATE" "$WF"; do
  [[ -f "$f" ]] || { fail "present" "missing ${f#"$ROOT"/}"; missing=1; }
done
[[ $missing -eq 0 ]] || { echo "=== results: $PASS passed, $FAIL failed ==="; exit 1; }
pass "present" "gate script and brew-install workflow exist"
[[ -x "$GATE" ]] && pass "executable" "the gate script is executable" || fail "executable" "the gate script is not executable"

# The version assertion must come from the tag. A literal there turns the next bump into a red
# leg that reads like a regression, which is the defect this gate exists to avoid.
plan() { TAG="$1" bash "$GATE" --plan 2>&1; }
out=$(plan v0.5.0); rc=$?
has "$out" "version=0.5.0" && [[ $rc -eq 0 ]] && pass "derive-stable" "v0.5.0 -> version 0.5.0" || fail "derive-stable" "v0.5.0 did not derive 0.5.0 (rc=$rc): $out"
out=$(plan v0.6.0-rc); rc=$?
has "$out" "version=0.6.0-rc" && [[ $rc -eq 0 ]] && pass "derive-prerelease" "v0.6.0-rc -> version 0.6.0-rc" || fail "derive-prerelease" "v0.6.0-rc did not derive 0.6.0-rc (rc=$rc): $out"
out=$(plan v1.2.3); rc=$?
has "$out" "version=1.2.3" && pass "derive-any" "the version tracks the tag, not this tree's Cargo version" || fail "derive-any" "v1.2.3 did not derive 1.2.3 (rc=$rc): $out"

# The formula is always used fully qualified: `brew test vibe-kit` is ambiguous the moment
# another tap carries that name, and the tap is shared with sibling projects.
out=$(plan v0.5.0)
has "$out" "formula=LennardZuendorf/tap/vibe-kit" && pass "qualified" "the formula is fully qualified" || fail "qualified" "the plan does not name the tap-qualified formula: $out"

for bad in 0.5.0 v0.5 v0.5.0- '' v0.5.0-.rc ; do
  TAG="$bad" bash "$GATE" --plan >/dev/null 2>&1
  rc=$?
  [[ $rc -eq 1 ]] && pass "reject-tag" "rejects malformed tag '${bad:-<empty>}'" || fail "reject-tag" "accepted malformed tag '${bad:-<empty>}' (rc=$rc)"
done
TAG=v0.5.0 bash "$GATE" --bogus >/dev/null 2>&1
[[ $? -eq 2 ]] && pass "usage" "an unknown argument exits 2" || fail "usage" "an unknown argument did not exit 2"

# Code lines only (comments carry version examples): the assertion compares against $VERSION,
# never a literal version string.
code=$(sed 's/#.*//' "$GATE")
has "$code" 'vibe $VERSION' && pass "version-from-variable" "the version assertion compares against \$VERSION" || fail "version-from-variable" "the version assertion does not use \$VERSION"
if grep -Eq 'vibe [0-9]+\.[0-9]+' <<<"$code"; then
  fail "no-version-literal" "a version literal appears in live code: $(grep -Eo 'vibe [0-9]+\.[0-9]+' <<<"$code" | head -n 1)"
else
  pass "no-version-literal" "no version literal in live code"
fi

# Cold tap: untap and remove the clone before tapping, so the load is proven from nothing.
untap_line=$(grep -n 'brew untap' "$GATE" | head -n 1 | cut -d: -f1)
tap_line=$(grep -nE '^ *brew tap ' "$GATE" | head -n 1 | cut -d: -f1)
[[ -n "$untap_line" && -n "$tap_line" && $untap_line -lt $tap_line ]] && pass "cold-tap" "untaps before tapping" || fail "cold-tap" "the tap is not untapped before it is tapped"

# Every brew verb that acts on the package uses the fully-qualified name.
for verb in install test uninstall; do
  has "$code" "brew $verb \"\$QUALIFIED\"" && pass "qualified-$verb" "brew $verb uses the fully-qualified name" || fail "qualified-$verb" "brew $verb does not use \$QUALIFIED"
done

# A sibling project's formula must never be part of this gate: an arch refusal there is not a
# vibe failure (shards-cli has no arm64 Linux build).
if grep -Eq 'brew (install|test|uninstall) [^$"]*(shards)' "$GATE"; then
  fail "no-siblings" "the gate installs a sibling project's package"
else
  pass "no-siblings" "the gate touches only its own formula"
fi

# TAP_URL is what makes the gate provable: point it at a scratch tap and the cold-tap failure
# reproduces locally.
has "$code" 'brew tap "$TAP" "$TAP_URL"' && pass "mutable" "TAP_URL can redirect the tap for a mutation run" || fail "mutable" "the tap cannot be redirected"

# --- the workflow that calls it ------------------------------------------------------------
wf=$(cat "$WF")
has "$wf" 'release:' && has "$wf" 'types: [published]' && pass "trigger" "fires on release: published" || fail "trigger" "does not fire on release: published"
has "$wf" 'workflow_dispatch:' && has "$wf" 'tag:' && pass "manual" "can re-check an old tag by dispatch" || fail "manual" "has no tag input for a manual run"
has "$wf" 'ubuntu-latest' && has "$wf" 'macos-latest' && pass "both-hosts" "runs on ubuntu-latest and macos-latest" || fail "both-hosts" "does not run on both hosted OSes"
has "$wf" 'bash scripts/check-brew-install.sh' && pass "calls-gate" "calls the gate script verbatim" || fail "calls-gate" "does not call scripts/check-brew-install.sh"
has "$wf" 'github.event.release.tag_name' && pass "tag-from-event" "takes the tag from the release event" || fail "tag-from-event" "does not take the tag from the release event"
# A pinned TAG value would make the leg pass or fail on a version nobody chose.
if grep -Eq 'TAG: *v?[0-9]+\.[0-9]+' <<<"$wf"; then
  fail "no-pinned-tag" "the workflow pins a literal TAG: $(grep -Eo 'TAG: *v?[0-9]+\.[0-9]+' <<<"$wf" | head -n 1)"
else
  pass "no-pinned-tag" "the workflow pins no literal TAG"
fi
# Prereleases never reach the tap; asserting one would be red by design.
has "$wf" "release.prerelease" && pass "skip-prerelease" "skips a prerelease release" || fail "skip-prerelease" "would go red on a prerelease by design"

echo "=== results: $PASS passed, $FAIL failed ==="
[[ $FAIL -eq 0 ]] || exit 1
exit 0
