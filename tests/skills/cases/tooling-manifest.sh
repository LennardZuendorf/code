# shellcheck shell=bash
# tests/skills/cases/tooling-manifest.sh — the manifest and the shipped skills cannot drift.
#
# `crates/vibe/src/tooling.rs` declares every tool the skills assume. A skill that starts
# to require something new must add it there, or this case fails. The compatibility line
# is the skills' own statement of what an agent needs before it can run them.

_TOOL_MANIFEST="$REPO_ROOT/crates/vibe/src/tooling.rs"
assert_population "tooling-manifest" "the manifest module exists" \
  "$([[ -f "$_TOOL_MANIFEST" ]] && echo 1 || echo 0)" 1

# Every tool in a root skill's `compatibility:` line is a manifest id.
_declared=0
for _skill in "$REPO_ROOT/vibe/SKILL.md" "$REPO_ROOT/flow/SKILL.md"; do
  _line="$(grep -m1 '^compatibility:' "$_skill" || true)"
  if [[ -z "$_line" ]]; then
    fail "tooling-manifest" "$(basename "$(dirname "$_skill")")/SKILL.md declares a compatibility line"
    continue
  fi
  _declared=$((_declared + 1))
  # `compatibility: Requires bash + jq. macOS and Linux.` -> `bash + jq`
  _needs="$(printf '%s\n' "$_line" | sed -E 's/^compatibility:[[:space:]]*//; s/^Requires[[:space:]]*//; s/\..*$//')"
  _old_ifs="$IFS"
  IFS='+'
  for _need in $_needs; do
    _need="$(printf '%s' "$_need" | tr -d '[:space:]')"
    [[ -n "$_need" ]] || continue
    if grep -q "id: \"$_need\"" "$_TOOL_MANIFEST"; then
      pass "tooling-manifest" "the manifest declares \`$_need\` (from $(basename "$(dirname "$_skill")")/SKILL.md)"
    else
      fail "tooling-manifest" "the manifest declares \`$_need\` (from $(basename "$(dirname "$_skill")")/SKILL.md)"
    fi
  done
  IFS="$_old_ifs"
done
assert_eq "tooling-manifest" "both root skills declare compatibility" "2" "$_declared"

# The manifest is the only copy of the ids.
for _id in vibe-spec vibe-flow superpowers feature-dev; do
  _hits="$(grep -rl "id: \"$_id\"" "$REPO_ROOT/crates/vibe/src" | wc -l | tr -d ' ')"
  assert_eq "tooling-manifest" "\`$_id\` is declared in one place" "1" "$_hits"
done

# Install and doctor read the same verdict instead of each keeping a list.
_install_reads="$(grep -c 'tooling::\(evaluate\|installed_ids\)' "$REPO_ROOT/crates/vibe/src/cmd/install.rs" || true)"
if [[ "$_install_reads" -ge 1 ]]; then
  pass "tooling-manifest" "install reads the shared verdict"
else
  fail "tooling-manifest" "install reads the shared verdict"
fi
_doctor_reads="$(grep -c 'tooling::evaluate' "$REPO_ROOT/crates/vibe/src/cmd/doctor.rs" || true)"
assert_eq "tooling-manifest" "doctor reads the shared verdict" "1" "$_doctor_reads"
