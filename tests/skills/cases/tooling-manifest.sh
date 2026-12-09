# shellcheck shell=bash
# tests/skills/cases/tooling-manifest.sh — the manifest and the shipped skills cannot drift.
#
# `crates/vibe/src/tooling.rs` declares every tool the skills assume. A skill that starts
# to require something new must add it there, or this case fails. The compatibility line
# is the skills' own statement of what an agent needs before it can run them.

_TOOL_MANIFEST="$REPO_ROOT/crates/vibe/src/tooling.rs"
assert_population "tooling-manifest" "the manifest module exists" \
  "$([[ -f "$_TOOL_MANIFEST" ]] && echo 1 || echo 0)" 1

# tooling-skill-reliability/7: derive coverage from the build inventory.
_inventory="$REPO_ROOT/crates/vibe/build.rs"
_sources="$(sed -n 's/^[[:space:]]*source: "\([^"]*\)",/\1/p' "$_inventory")"
_count_skills=0
for _src in $_sources; do
  _count_skills=$((_count_skills + 1))
  _file="$REPO_ROOT/$_src/SKILL.md"
  _name="$_src"; [[ "$_src" == tasks ]] && _name=task
  if [[ -f "$_file" ]]; then pass "tooling-skill-reliability/7" "$_name exists"; else fail "tooling-skill-reliability/7" "$_name missing"; continue; fi
  if grep -q "^name: $_name$" "$_file"; then pass "tooling-skill-reliability/7" "$_name frontmatter"; else fail "tooling-skill-reliability/7" "$_name frontmatter"; fi
  _links="$(resolve_links "$_file" "$REPO_ROOT")"; if [[ -z "$_links" ]]; then pass "tooling-skill-reliability/7" "$_name links"; else fail "tooling-skill-reliability/7" "$_name links: $_links"; fi
done
assert_eq "tooling-skill-reliability/7" "all six packaged skills covered" "6" "$_count_skills"
# Every card declares prerequisites in a parseable form. `vibe` is the base CLI,
# not an extra installed by its own tooling manifest.
for _src in $_sources; do
  _compat="$(sed -n 's/^compatibility: //p' "$REPO_ROOT/$_src/SKILL.md")"
  _required="$(printf '%s' "$_compat" | sed -n 's/^Required: \([^.;]*\)\. Optional: .*/\1/p')"
  _optional="$(printf '%s' "$_compat" | sed -n 's/^Required: [^.;]*\. Optional: \([^.;]*\)\..*/\1/p')"
  if [[ -z "$_required" || -z "$_optional" ]]; then
    fail "tooling-skill-reliability/7" "$_src declares parseable tool requirements"
    continue
  fi
  for _mode in required optional; do
    _value="$_required"; [[ "$_mode" == optional ]] && _value="$_optional"
    _words="$(printf '%s' "$_value" | tr ',' ' ')"
    for _tool in $_words; do
      [[ "$_tool" == none ]] && continue
      if [[ "$_tool" == vibe ]]; then
        if [[ "$_mode" == required ]]; then pass "tooling-skill-reliability/7" "$_src needs the base CLI"; else fail "tooling-skill-reliability/7" "$_src base CLI status"; fi
        continue
      fi
      _status="$(awk -v id="$_tool" '$0 ~ "id: \"" id "\"" { f=1 } f && /required:/ { print $2; exit }' "$_TOOL_MANIFEST" | tr -d ',')"
      _want=false; [[ "$_mode" == required ]] && _want=true
      assert_eq "tooling-skill-reliability/7" "$_src $_tool $_mode matches manifest" "$_want" "$_status"
    done
  done
done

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
