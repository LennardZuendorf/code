# shellcheck shell=bash
# tests/skills/cases/setup.sh — self-tests for tests/skills/lib.sh (skill-revision/1).
# Sourced by run.sh after lib.sh. Each lint is checked against a violating
# fixture and a passing control.

_t="$(mktemp -d)"
_cleanup_setup() { rm -rf "$_t"; }
trap _cleanup_setup EXIT

# --- lint_description --------------------------------------------------------
cat > "$_t/good.md" <<'FIX'
---
name: good
description: Use when a repo keeps a spec and the work changes what the product does, so the durable record must be read first.
---
body
FIX
cat > "$_t/bad.md" <<'FIX'
---
name: bad
description: Routes to the right phase for <feature> work.
---
body
FIX
cat > "$_t/assertive.md" <<'FIX'
---
name: assertive
description: |
  You MUST use this before changing what the product does,
  including one-line fixes.
---
body
FIX
cat > "$_t/first.md" <<'FIX'
---
name: first
description: Use when I need to check my notes.
---
body
FIX

out="$(lint_description "$_t/good.md")"; rc=$?
assert_rc "skill-revision/1" "lint_description passes a good description" 0 "$rc"
assert_eq "skill-revision/1" "lint_description prints nothing for a good description" "" "$out"

out="$(lint_description "$_t/bad.md")"; rc=$?
assert_rc "skill-revision/1" "lint_description fails a bad description" 1 "$rc"
assert_eq "skill-revision/1" "lint_description names two violations" "2" "$(printf '%s\n' "$out" | grep -c .)"

lint_description "$_t/assertive.md" assertive >/dev/null; rc=$?
assert_rc "skill-revision/1" "assertive mode skips the Use when check" 0 "$rc"
lint_description "$_t/assertive.md" >/dev/null; rc=$?
assert_rc "skill-revision/1" "default mode requires Use when" 1 "$rc"
lint_description "$_t/first.md" >/dev/null; rc=$?
assert_rc "skill-revision/1" "first person is a violation" 1 "$rc"

# The quote exemption must not become an escape hatch: a quoted span is content,
# but first person in the author's own words is still a violation.
printf -- '---\nname: quoted\ndescription: Use when reviewing. "where are we" is fine here.\n---\n' > "$_t/quoted.md"
lint_description "$_t/quoted.md" >/dev/null; rc=$?
assert_rc "skill-revision/1" "a quoted user phrase is not a first-person violation" 0 "$rc"
printf -- '---\nname: author\ndescription: Use when reviewing. I built this and we ship it.\n---\n' > "$_t/author.md"
lint_description "$_t/author.md" >/dev/null; rc=$?
assert_rc "skill-revision/1" "first person outside quotes still fails" 1 "$rc"

long="$(printf 'x%.0s' $(seq 1 520))"
printf -- '---\nname: long\ndescription: Use when %s\n---\n' "$long" > "$_t/long.md"
out="$(lint_description "$_t/long.md")"; rc=$?
assert_rc "skill-revision/1" "over 500 chars is a violation" 1 "$rc"
assert_contains "skill-revision/1" "the violation names the length" "$out" "500"

# The lint above only proves the linter works. This proves the product obeys it:
# every shipped skill description is held to the same 500-char budget, so a new
# skill cannot arrive with a description the linter would reject.
_skill_viol=0
for _s in vibe flow spec review tasks config; do
  _sk="$REPO_ROOT/$_s/SKILL.md"
  [[ -s "$_sk" ]] || { _skill_viol=$((_skill_viol + 1)); echo "        missing: $_s/SKILL.md"; continue; }
  lint_description "$_sk" assertive >/dev/null || { _skill_viol=$((_skill_viol + 1)); echo "        over budget: $_s/SKILL.md"; }
done
assert_eq "skill-revision/1" "all six shipped skill descriptions stay within the 500-char budget" "0" "$_skill_viol"

# A description must be a BLOCK SCALAR, never a quoted one-liner. The trigger
# phrases are full of quotes ("where are we", "archive my task"); inside a
# double-quoted YAML scalar each one needs escaping, and a missing backslash
# makes the frontmatter invalid — a strict parser drops the skill, a lenient one
# truncates the description at the first inner quote, so the triggers vanish.
# That is exactly what shipped in the five-skill change: flow, review and task
# were invalid YAML while every check stayed green.
_quoting_bad=0
for _s in vibe flow spec review tasks config; do
  _line="$(awk '/^description:/{print; exit}' "$REPO_ROOT/$_s/SKILL.md")"
  case "$_line" in
    "description: >-"|"description: |-"|"description: |"|"description: >") ;;
    *) _quoting_bad=$((_quoting_bad + 1)); echo "        quoted, not a block scalar: $_s/SKILL.md" ;;
  esac
done
assert_eq "skill-revision/1" "every shipped description is a block scalar" "0" "$_quoting_bad"
# Negative half: the predicate must actually fail a quoted description.
printf -- '---\nname: q\ndescription: "Use this ALWAYS when \\"x\\" appears"\n---\n' > "$_t/quoted-desc.md"
_line="$(awk '/^description:/{print; exit}' "$_t/quoted-desc.md")"
case "$_line" in
  "description: >-"|"description: |-"|"description: |"|"description: >") _q=0 ;;
  *) _q=1 ;;
esac
assert_eq "skill-revision/1" "a quoted description is flagged by the block-scalar rule" "1" "$_q"

# --- lint_frontmatter ---------------------------------------------------------
out="$(lint_frontmatter "$_t/good.md" "name description" good)"; rc=$?
assert_rc "skill-revision/1" "lint_frontmatter passes a clean file" 0 "$rc"
printf -- '---\nname: x\ndescription: Use when y\nbogus: 1\n---\n' > "$_t/extra.md"
out="$(lint_frontmatter "$_t/extra.md" "name description" x)"; rc=$?
assert_rc "skill-revision/1" "lint_frontmatter fails an extra key" 1 "$rc"
assert_contains "skill-revision/1" "the extra key is named" "$out" "bogus"
out="$(lint_frontmatter "$_t/good.md" "name description" other)"; rc=$?
assert_rc "skill-revision/1" "lint_frontmatter fails a wrong name" 1 "$rc"
printf 'no frontmatter\n' > "$_t/nofm.md"
lint_frontmatter "$_t/nofm.md" "name description" x >/dev/null; rc=$?
assert_rc "skill-revision/1" "lint_frontmatter fails missing delimiters" 1 "$rc"

# --- words_outside ------------------------------------------------------------
cat > "$_t/words.md" <<'FIX'
---
name: w
description: Use when counting.
---
one two three
<!-- vibe:doctrine -->
inside the doctrine block these words do not count at all
<!-- /vibe:doctrine -->
four five
<!-- vibe:orders:idle -->
orders words do not count either
<!-- /vibe:orders -->
FIX
assert_eq "skill-revision/1" "words_outside counts only words outside frontmatter and blocks" "5" "$(words_outside "$_t/words.md")"

# --- pressure_ok --------------------------------------------------------------
mkp() { # <file> <red reps> <green reps> <verdict>
  { echo "# skill-revision/1 — fixture"; echo "Pressures: time, sunk cost, authority"; echo "## RED (without the change)"
    local i=1; while [[ "$i" -le "$2" ]]; do echo "- rep $i: A — \"quote\""; i=$((i + 1)); done
    echo "## GREEN (with the change)"
    i=1; while [[ "$i" -le "$3" ]]; do echo "- rep $i: B — \"quote\""; i=$((i + 1)); done
    echo "## Verdict"; echo "$4"; } > "$1"
}
mkp "$_t/red-only.md" 5 0 "pending"
pressure_ok "$_t/red-only.md"; rc=$?
assert_rc "skill-revision/1" "pressure_ok fails a RED-only file" 1 "$rc"
mkp "$_t/full.md" 5 5 "GREEN 5/5"
pressure_ok "$_t/full.md"; rc=$?
assert_rc "skill-revision/1" "pressure_ok passes RED and GREEN with 5 reps each" 0 "$rc"
mkp "$_t/norred.md" 5 0 "NO-RED"
pressure_ok "$_t/norred.md"; rc=$?
assert_rc "skill-revision/1" "pressure_ok passes a NO-RED verdict" 0 "$rc"
mkp "$_t/fewred.md" 4 5 "GREEN 5/5"
pressure_ok "$_t/fewred.md"; rc=$?
assert_rc "skill-revision/1" "pressure_ok fails fewer than 5 RED reps" 1 "$rc"
printf 'not a scenario\n' > "$_t/nohdr.md"
pressure_ok "$_t/nohdr.md"; rc=$?
assert_rc "skill-revision/1" "pressure_ok fails a file without the header line" 1 "$rc"

# --- fixed_root_hits ----------------------------------------------------------
printf 'write docs/spec/plan.md\n' > "$_t/hit.md"
assert_eq "skill-revision/1" "fixed_root_hits counts a fixed target" "1" "$(fixed_root_hits "$_t/hit.md" | grep -c .)"
printf 'without the binary docs/spec/ when it exists\nthe spec root (docs/spec) is neutral\nnothing here\n' > "$_t/ok.md"
assert_eq "skill-revision/1" "fixed_root_hits skips the defining lines" "0" "$(fixed_root_hits "$_t/ok.md" | grep -c .)"

# --- links --------------------------------------------------------------------
mkdir -p "$_t/repo/spec/sub" "$_t/repo/flow" "$_t/repo/.agents/skills"
ln -s ../../spec "$_t/repo/.agents/skills/spec"
ln -s ../../flow "$_t/repo/.agents/skills/vibe"
ln -s ../../vibe "$_t/repo/.agents/skills/vibe-root"
mkdir -p "$_t/repo/vibe"
printf 'x\n' > "$_t/repo/spec/sub/a.md"
cat > "$_t/repo/spec/SKILL.md" <<'FIX'
See [a](sub/a.md#frag), [web](https://example.com/x), [anchor](#top) and [gone](sub/missing.md).

```
[fenced](nope.md)
```
FIX
out="$(md_links "$_t/repo/spec/SKILL.md")"
assert_eq "skill-revision/1" "md_links lists relative targets outside fences, fragments stripped" "sub/a.md
sub/missing.md" "$out"
out="$(resolve_links "$_t/repo/spec/SKILL.md" "$_t/repo")"; rc=$?
assert_rc "skill-revision/1" "resolve_links fails on a missing target" 1 "$rc"
assert_contains "skill-revision/1" "resolve_links names the missing target" "$out" "sub/missing.md"
printf 'See [a](sub/a.md).\n' > "$_t/repo/spec/OK.md"
out="$(resolve_links "$_t/repo/spec/OK.md" "$_t/repo")"; rc=$?
assert_rc "skill-revision/1" "resolve_links passes when source and layout resolve" 0 "$rc"

# --- population guard ---------------------------------------------------------
out="$(assert_population "skill-revision/1" "fixture population" 0 1 2>&1)"
assert_contains "skill-revision/1" "assert_population fails under its floor" "$out" "FAIL"

# --- setup orders stay byte-identical to main (cloud-install/13) --------------
# The cloud feature belongs in the `## setup` prose below the orders table; these
# two blocks are injected into every turn and must not be trimmed to pay for it.
# The block body between the start and end markers, so a second line cannot hide.
_orders_block() { awk -v s="<!-- vibe:orders:$1 -->" '$0 == s { on = 1; next } on && /^<!-- \/vibe:orders -->$/ { exit } on' "${2:-$REPO_ROOT/flow/SKILL.md}"; }
_detect="$(_orders_block setup.detect)"
_apply="$(_orders_block setup.apply)"
# main's text, verbatim: a byte-identity pin, not a substring a shorter line can satisfy.
_main_detect='skill=vibe · read-only audit: .agents/flow machine+policy+skill, AGENTS.md block, adapters · report missing/present · preflight plugins · write nothing · accept: report lists both · done → vibe-flow state set setup.apply'
_main_apply='skill=vibe · apply requested setup: merge instructions, .agents/flow data, spec root if asked else spec-less, opt-in symlinks · never clobber (diff+ask) · regen active rules · accept: items present, no clobbered file · done → vibe-flow state set idle'
assert_eq "cloud-install/13" "setup.detect is byte-identical to main" "$_main_detect" "$_detect"
assert_eq "cloud-install/13" "setup.apply is byte-identical to main" "$_main_apply" "$_apply"
_bad=0
for _o in "$_detect" "$_apply"; do
  [[ "$(printf '%s\n' "$_o" | grep -c .)" == 1 ]] || _bad=1
  [[ "${#_o}" -le 400 ]] || _bad=1
done
assert_eq "cloud-install/13" "each setup order is one line within 400 bytes" "0" "$_bad"
printf '<!-- vibe:orders:x -->\nfirst\nsecond\n<!-- /vibe:orders -->\n' > "$_t/two-line-orders.md"
assert_eq "cloud-install/13" "the block extractor sees a second line (the one-line check can fail)" "2" "$(_orders_block x "$_t/two-line-orders.md" | grep -c .)"

# --- the cloud guidance lives in the `## setup` prose -------------------------
_setup_prose="$(awk '/^## setup$/ { on = 1; next } on && /^## / { exit } on' "$REPO_ROOT/flow/SKILL.md")"
# A backtick inside a single-quoted string trips SC2016, and dropping it from
# the expectation silently weakens the test rather than fixing it: the assertion
# then passes even if the prose stops naming the flag. Build the backtick once
# and keep the full phrase in a double-quoted expectation.
_bt="$(printf '\140')"
assert_contains "cloud-install/13" "setup prose installs vibe at user scope from the environment script" "$_setup_prose" "installs vibe at user scope (${_bt}vibe install --claude-cloud${_bt})"
assert_contains "cloud-install/13" "setup prose says to commit the AGENTS.md block first" "$_setup_prose" "vibe block from a local checkout first"
assert_contains "cloud-install/13" "setup prose names the AGENTS.md block it commits" "$_setup_prose" "${_bt}AGENTS.md${_bt}"
assert_contains "cloud-install/13" "setup prose writes no hooks or settings into the repo" "$_setup_prose" 'write no hooks or settings into the repo'
assert_contains "cloud-install/13" "setup prose points at the README cloud recipe" "$_setup_prose" '"Claude Code on the web" recipe'
# tooling-skill-reliability/7: prose lists every machine transition in order.
if command -v jq >/dev/null 2>&1; then
  _transitions="$(mktemp)"
  jq -r '.states | to_entries[] | "\(.key)|\(.value.next | join(", "))"' "$REPO_ROOT/flow/state-machine.json" > "$_transitions"
  while IFS='|' read -r _state _next; do
    _row="$(grep -F "| \`$_state\` |" "$REPO_ROOT/flow/SKILL.md" || true)"
    assert_contains "tooling-skill-reliability/7" "$_state transitions match machine" "$_row" "| $_next |"
  done < "$_transitions"
  rm -f "$_transitions"
fi
