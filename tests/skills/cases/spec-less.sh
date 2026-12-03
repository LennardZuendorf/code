# shellcheck shell=bash
# tests/skills/cases/spec-less.sh — spec-less mode is stated, not a setup failure.
# Sourced by run.sh after lib.sh.

_F="$REPO_ROOT/flow/SKILL.md"
_SKILL="$(tr -s '[:space:]' ' ' < "$_F")"
_SETUP_REF="$(tr -s '[:space:]' ' ' < "$REPO_ROOT/spec/reference/setup.md")"
_section() { awk -v h="## $2" '$0 == h { f = 1; next } /^## / && f { exit } f' "$1" | tr -s '[:space:]' ' '; }

assert_contains "spec-less/1" "the spec setup reference names spec-less mode" "$_SETUP_REF" "spec-less"
assert_contains "spec-less/1" "spec setup seeds only when asked" "$_SETUP_REF" "only when the user asked"

_setup="$(_section "$_F" setup)"
assert_contains "spec-less/1" "setup creates a spec root only when asked" "$_setup" "only when the user asked"
assert_contains "spec-less/1" "setup records spec-less mode" "$_setup" "spec-less"
if [[ "$_setup" == *"baseline spec root"* ]]; then
  fail "spec-less/1" "setup no longer demands a baseline spec root"
else
  pass "spec-less/1" "setup no longer demands a baseline spec root"
fi

_strategy="$(_section "$_F" strategy)"
assert_contains "spec-less/1" "strategy says it needs a spec root" "$_strategy" "needs a spec root"

_quick="$(_section "$_F" quick)"
assert_contains "spec-less/1" "quick works without a spec root" "$_quick" "without a spec root"
assert_contains "spec-less/1" "quick names the evidence receipt" "$_quick" ".vibe/run/flow/evidence/quick.md"

assert_contains "spec-less/1" "the shipped skill names specMode" "$_SKILL" "specMode"
