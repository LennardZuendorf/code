#!/usr/bin/env bash
# vibe-spec: literal-file
# flow/tests/adapters/run.sh — behaviour tests for agent-instructions (merge-agents.sh,
# template, manifest). Pure bash; no bats. Each test cites its plan unit ID.
#
# The installer-driven legs (hooks and settings wiring against a real install, the
# old install.sh action model, host plugins and global skills) were retired with
# the shell installer; the `vibe` binary owns install and its tests live under
# crates/vibe/tests.

# The `cond && pass || fail` reporting idiom is intentional and safe here:
# pass()/fail() always return 0, so fail never runs spuriously after pass.
# shellcheck disable=SC2015
set -uo pipefail

# Repo root by upward marker search (.spec / .git) — depth- and symlink-agnostic:
# resolves the physical path so real and symlinked invocations converge.
_find_repo_root() {
  local d; d="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
  while [[ "$d" != "/" ]]; do
    [[ -d "$d/.spec" || -e "$d/.git" ]] && { printf '%s\n' "$d"; return 0; }
    d="$(dirname "$d")"
  done
  return 1
}
REPO_ROOT="$(_find_repo_root)" || { echo "cannot locate repo root (.spec/.git)" >&2; exit 1; }
MERGE="$REPO_ROOT/.agents/skills/vibe/scripts/merge-agents.sh"
TEMPLATE="$REPO_ROOT/.agents/skills/vibe/reference/templates/AGENTS.md"
ADAPTERS_JSON="$REPO_ROOT/.agents/skills/vibe/reference/adapters.json"

# F7: set-state.sh hands the write to `vibe-flow` whenever that binary is on
# PATH — the binary is the one gate (D27). These fixtures drive the FALLBACK
# writer and deliberately walk edges the gate refuses (idle -> feature.impl,
# an unconfirmed feature.plan -> feature.impl), so an ambient `vibe-flow` from a
# developer's `cargo install` would switch the suite onto the gate and fail it
# locally while CI, which never installs the binary, stayed green. Hide it. The
# flow suite owns the delegation fixtures, with its own stub on PATH.
if _vf_bin="$(command -v vibe-flow 2>/dev/null)"; then
  _vf_masked=""
  IFS=':' read -r -a _vf_dirs <<< "$PATH"
  for _vf_dir in ${_vf_dirs[@]+"${_vf_dirs[@]}"}; do
    [[ "$_vf_dir" == "$(dirname "$_vf_bin")" ]] && continue
    _vf_masked="${_vf_masked:+$_vf_masked:}$_vf_dir"
  done
  PATH="$_vf_masked"
  export PATH
  unset _vf_bin _vf_masked _vf_dirs _vf_dir
fi

PASS=0
FAIL=0
pass() { echo "  PASS [$1] $2"; PASS=$((PASS + 1)); }
fail() { echo "  FAIL [$1] $2"; FAIL=$((FAIL + 1)); }
assert_contains()     { if [[ "$3" == *"$4"* ]]; then pass "$1" "$2"; else fail "$1" "$2"; echo "        want contains: $4"; echo "        got: $3"; fi; }
assert_not_contains() { if [[ "$3" != *"$4"* ]]; then pass "$1" "$2"; else fail "$1" "$2"; echo "        want NOT contains: $4"; fi; }
assert_eq()           { if [[ "$3" == "$4" ]]; then pass "$1" "$2"; else fail "$1" "$2"; echo "        want: $4"; echo "        got: $3"; fi; }
# macOS sets $TMPDIR WITH a trailing slash, so the naive template yields a
# literal `…/T//vibe-adapt.XXXXXX` that BSD mktemp hands back verbatim — while
# install.sh normalizes its target through `cd … && pwd`, which collapses the
# `//`. Same directory, different string, two spurious failures. Strip it once.
mktmp() { local t="${TMPDIR:-/tmp}"; mktemp -d "${t%/}/vibe-adapt.XXXXXX"; }
# mkshim TOOL... — a PATH dir symlinking a broad toolset MINUS the named tools, to
# exercise graceful-degrade when an optional executor (jq / awk) is unavailable on
# a target. Prints the dir path.
mkshim() {
  local dir; dir="$(mktmp)"
  local excl=" $* " t p
  for t in bash sh mkdir dirname basename date mktemp mv cp rm rmdir sed grep head tail cat env awk find readlink ln chmod cmp diff sort cksum jq; do
    [[ "$excl" == *" $t "* ]] && continue
    p="$(command -v "$t" 2>/dev/null)" && ln -s "$p" "$dir/$t"
  done
  printf '%s\n' "$dir"
}

echo "=== agent-instructions/2 — template + manifest ==="
grep -qF '<!-- vibe:instructions:start -->' "$TEMPLATE" && grep -qF '<!-- vibe:active-rules:start -->' "$TEMPLATE" \
  && pass "agent-instructions/2" "template has instructions + active-rules markers" \
  || fail "agent-instructions/2" "template markers"
out="$(jq -r '.adapters[].file' "$ADAPTERS_JSON" 2>/dev/null | tr '\n' ' ')"
assert_contains "agent-instructions/2" "adapters.json lists CLAUDE.md and WARP.md" "$out" "CLAUDE.md"
assert_contains "agent-instructions/2" "adapters.json lists WARP.md" "$out" "WARP.md"

# The catalogue is DATA, and this is what makes that true rather than aspirational.
# adapters.json says of itself "Extend this list to add runtimes without editing

echo "=== agent-instructions/3 — merge-agents.sh ==="
# inject-triggers/6 fix round 2 — STDERR IS ASSERTED, not discarded.
#
# Of the 17 $MERGE invocations in this file, 8 discarded stderr and the one that
# captured it only asserted a warning was PRESENT. A `tmp: unbound variable`
# regression (a RETURN trap firing a second time with its locals out of scope)
# therefore printed on every single run while this suite reported 184 passed,
# 0 failed — the script "worked", noisily, and nothing could tell.
#
# merge_run runs merge-agents.sh with stdout and stderr captured SEPARATELY,
# leaves stdout in $MERGE_STDOUT for the caller, and asserts stderr is exactly
# empty. The divergent-append path is the one case that must warn; it keeps
# using a plain call with 2>&1 and asserts the warning's presence.
MERGE_STDOUT=""
merge_run() {
  local desc="$1"; shift
  local errf rc
  errf="$(mktmp)/stderr"
  MERGE_STDOUT="$(bash "$MERGE" "$@" 2>"$errf")"
  rc=$?
  local errtxt; errtxt="$(cat "$errf")"; rm -f "$errf"
  if [[ -z "$errtxt" ]]; then
    pass "inject-triggers/6" "stderr clean: $desc"
  else
    fail "inject-triggers/6" "stderr clean: $desc"
    echo "        stderr: $errtxt"
  fi
  return $rc
}
# create
d="$(mktmp)"; merge_run "merge case 1 (create from template)" "$d"
merge_run "merge case 1 re-run (create -> no-op)" "$d"
grep -qF '<!-- vibe:instructions:start -->' "$d/AGENTS.md" && pass "agent-instructions/3" "missing -> create from template" || fail "agent-instructions/3" "create"
# preserve preamble + replace inner + idempotent
d="$(mktmp)"; { echo "## Our Team"; echo "keep me"; echo ""; cat "$TEMPLATE"; } > "$d/AGENTS.md"
merge_run "merge case 2 (replace the instructions block)" "$d"
grep -qF "keep me" "$d/AGENTS.md" && pass "agent-instructions/3" "user preamble preserved (R2)" || fail "agent-instructions/3" "preamble"
merge_run "merge case 2 re-run (no-op)" "$d"
assert_contains "agent-instructions/3" "re-run is a no-op" "$MERGE_STDOUT" "no-op"
# constitution migration
d="$(mktmp)"; printf '# R\n\n<!-- vibe:constitution:start -->\nold\n<!-- vibe:constitution:end -->\n' > "$d/AGENTS.md"
merge_run "merge case 3 (constitution -> instructions migration)" "$d"
merge_run "merge case 3 re-run (no-op)" "$d"
grep -qF '<!-- vibe:instructions:start -->' "$d/AGENTS.md" && ! grep -qF 'vibe:constitution' "$d/AGENTS.md" \
  && pass "agent-instructions/3" "constitution -> instructions migration" || fail "agent-instructions/3" "migration"
# merge case 4 — no markers, but the body IS the template's instructions body:
# wrap it in markers instead of appending a second copy. Built with the same
# marker/comment stripping merge's own `tcore` does, since `normalize()` only
# compares blank-squeezed text.
d="$(mktmp)"
awk '/vibe:instructions:start/{f=1;next} /vibe:instructions:end/{f=0} f' "$TEMPLATE" \
  | awk '/^<!-- Managed by vibe/{c=1} c&&/-->$/{c=0;next} !c' > "$d/AGENTS.md"
merge_run "merge case 4 (wrap an unmarked-equivalent body)" "$d"
assert_contains "agent-instructions/3" "unmarked-equivalent body is WRAPPED, not appended twice" "$MERGE_STDOUT" "wrapped"
assert_eq "agent-instructions/3" "wrap does not duplicate the body" \
  "$(grep -c '^## Working model' "$d/AGENTS.md")" "1"
merge_run "merge case 4 re-run (no-op)" "$d"
rm -rf "$d"
# merge case 5 — divergent -> append + warn, preserve content. THE ONE PATH THAT
# IS SUPPOSED TO WRITE TO STDERR, so it is asserted by content rather than by
# emptiness: exactly the two merge-agents WARN lines, nothing else. Anything
# unexpected on stderr here (a `tmp: unbound variable`, a stray tool error) fails
# this the same way it fails the merge_run cases above.
d="$(mktmp)"; printf '# Different\n\nmine\n' > "$d/AGENTS.md"
errf="$(mktmp)/err"; out="$(bash "$MERGE" "$d" 2>"$errf")"
{ grep -qF "mine" "$d/AGENTS.md" && grep -qF '<!-- vibe:instructions:start -->' "$d/AGENTS.md"; } \
  && assert_contains "agent-instructions/3" "divergent appends + warns" "$out" "append" \
  || fail "agent-instructions/3" "divergent append"
assert_eq "inject-triggers/6" "divergent path writes exactly 2 stderr lines, both merge-agents WARNs" \
  "$(wc -l < "$errf" | tr -d ' ')/$(grep -c '^merge-agents: WARN — ' "$errf")" "2/2"
# reversed markers must be refused, not silently mangled (content-safety invariant)
d="$(mktmp)"; printf '# R\n<!-- vibe:instructions:end -->\nmid\n<!-- vibe:instructions:start -->\ntail\n' > "$d/AGENTS.md"
rmbefore="$(cat "$d/AGENTS.md")"
if bash "$MERGE" "$d" >/dev/null 2>&1; then fail "agent-instructions/3" "reversed markers must be refused"; else pass "agent-instructions/3" "reversed markers refused (content safety)"; fi
assert_eq "agent-instructions/3" "reversed-marker file left untouched" "$(cat "$d/AGENTS.md")" "$rmbefore"
# link: skip correct, block real file
d="$(mktmp)"; merge_run "merge before link (create)" "$d"
merge_run "link CLAUDE.md" link CLAUDE.md "$d"
merge_run "link CLAUDE.md re-run (idempotent skip)" link CLAUDE.md "$d"
assert_contains "agent-instructions/5" "symlink idempotent skip" "$MERGE_STDOUT" "skip"
[[ -L "$d/CLAUDE.md" && "$(readlink "$d/CLAUDE.md")" == "AGENTS.md" ]] && pass "agent-instructions/5" "relative symlink to AGENTS.md" || fail "agent-instructions/5" "symlink target"
printf 'real\n' > "$d/WARP.md"
if bash "$MERGE" link WARP.md "$d" >/dev/null 2>&1; then fail "agent-instructions/5" "real file must not be clobbered"; else pass "agent-instructions/5" "real file blocked (R5)"; fi
# awk-less unmerge (marker lookup is grep -n + sed, not awk): with awk absent the
# unmerge path still strips BOTH managed blocks. Discriminating — the old awk
# marker lookup exits 127 under set -e and leaves the block intact.
NOAWK="$(mkshim awk)"
d="$(mktmp)"; merge_run "merge before awk-less unmerge (create)" "$d"
printf '\n## My Team\nkeep this prose\n' >> "$d/AGENTS.md"   # user prose => not a pure stub
PATH="$NOAWK" "$NOAWK/bash" "$MERGE" unmerge "$d" >/dev/null 2>&1
{ ! grep -qF 'vibe:instructions:start' "$d/AGENTS.md" && ! grep -qF 'vibe:active-rules:start' "$d/AGENTS.md" && grep -qF 'keep this prose' "$d/AGENTS.md"; } \
  && pass "agent-instructions/3" "awk-less unmerge strips both blocks, keeps user prose" \
  || fail "agent-instructions/3" "awk-less unmerge strips both blocks, keeps user prose"
# branded-title cleanup, scenario 1 (user prose outside markers): after stripping
# the blocks, the stranded '# AGENTS.md — vibe Engineering Guide' title vibe wrote
# is removed too, leaving only the user's prose.
grep -qF 'vibe Engineering Guide' "$d/AGENTS.md" \
  && fail "agent-instructions/3" "unmerge removes the stranded vibe-branded title (user-prose case)" \
  || pass "agent-instructions/3" "unmerge removes the stranded vibe-branded title (user-prose case)"
rm -rf "$NOAWK" "$d"
# branded-title cleanup, scenario 2 (active-rules regenerated post-install): the
# regenerated block makes the file diverge from the pristine stub, so the stub
# short-circuit does not fire; stripping the blocks strands the title. Removing it
# leaves only whitespace, so the vibe-created file is deleted (no orphan title).
d="$(mktmp)"; merge_run "merge before active-rules regen (create)" "$d"
sed 's/_No lessons recorded yet\._/- do the thing/' "$d/AGENTS.md" > "$d/AGENTS.md.n" && mv "$d/AGENTS.md.n" "$d/AGENTS.md"
merge_run "unmerge (regen case)" unmerge "$d"
[[ ! -e "$d/AGENTS.md" ]] \
  && pass "agent-instructions/3" "unmerge deletes the file when only the branded title would remain (regen case)" \
  || fail "agent-instructions/3" "unmerge deletes the file when only the branded title would remain (regen case)"
rm -rf "$d"
# branded-title cleanup, scenario 3 (title MID-FILE): a user who added prose ABOVE
# the vibe title still gets the orphaned title removed on unmerge — the strip is by
# FIRST exact match, wherever it sits, not line 1 only. Discriminating: the old
# head -n1 check sees the user's heading on line 1 and leaves a mid-file title.
d="$(mktmp)"; merge_run "merge before mid-file-title unmerge (create)" "$d"
{ printf '## Top\nkeep top\n\n'; cat "$d/AGENTS.md"; printf '\n## Footer\nkeep bottom\n'; } > "$d/AGENTS.md.n" && mv "$d/AGENTS.md.n" "$d/AGENTS.md"
grep -qF '# AGENTS.md — vibe Engineering Guide' "$d/AGENTS.md" || fail "agent-instructions/3" "precondition: mid-file title present before unmerge"
merge_run "unmerge (mid-file title)" unmerge "$d"
{ ! grep -qF 'vibe Engineering Guide' "$d/AGENTS.md" && grep -qF 'keep top' "$d/AGENTS.md" && grep -qF 'keep bottom' "$d/AGENTS.md"; } \
  && pass "agent-instructions/3" "unmerge strips a MID-FILE vibe title (prose above it), keeps user prose" \
  || fail "agent-instructions/3" "unmerge strips a MID-FILE vibe title (prose above it), keeps user prose"
rm -rf "$d"
# branded-title cleanup, scenario 4 (no title present): a file carrying managed
# blocks but NO vibe title line keeps its own line 1 — the title strip is a no-op.
# Discriminating: an unconditional 'sed 1d' would eat the user's first line.
d="$(mktmp)"
{ printf '## User Heading\nsome prose\n\n'; sed -n '/vibe:instructions:start/,/vibe:active-rules:end/p' "$TEMPLATE"; } > "$d/AGENTS.md"
merge_run "unmerge (no title present)" unmerge "$d"
{ [[ "$(head -n1 "$d/AGENTS.md")" == "## User Heading" ]] && grep -qF 'some prose' "$d/AGENTS.md" \
  && ! grep -qF 'vibe:instructions:start' "$d/AGENTS.md"; } \
  && pass "agent-instructions/3" "unmerge leaves a no-title file's line 1 intact (title strip no-op)" \
  || fail "agent-instructions/3" "unmerge leaves a no-title file's line 1 intact (title strip no-op)"
rm -rf "$d"

echo ""
echo "=== agent-instructions — shipped template merge parity ==="
# The repo's dogfood guide keeps user-owned instructions outside the managed
# block; the shipped template is the source for install targets.
d="$(mktmp)"; cp "$TEMPLATE" "$d/AGENTS.md"
before="$(cksum < "$d/AGENTS.md")"
merge_run "merge into the shipped template (parity no-op)" "$d"
after="$(cksum < "$d/AGENTS.md")"
assert_eq "agent-instructions/2" "shipped template merge is byte-identical (no drift)" "$after" "$before"
# A damaged managed block must be repaired from the shipped template.
d="$(mktmp)"; sed '/^## Working model$/d' "$TEMPLATE" > "$d/AGENTS.md"
cmp -s "$d/AGENTS.md" "$TEMPLATE" && fail "agent-instructions/2" "precondition: corrupted template differs" || true
merge_run "merge repairs a drifted shipped template" "$d"
cmp -s "$d/AGENTS.md" "$TEMPLATE" \
  && pass "agent-instructions/2" "merge repairs the shipped template from its source" \
  || fail "agent-instructions/2" "merge repairs the shipped template from its source"
rm -rf "$d"


echo ""
echo "=== conductor reconciliation/6 — repository-local Claude adapter ==="
# Source compatibility only: install.sh is a release bootstrapper, not a fixture
# builder. The installed plugin route is covered by crates/vibe/tests.
SETTINGS="$REPO_ROOT/.claude/settings.json"
for pair in "SessionStart:session-start-doctrine.sh" "UserPromptSubmit:user-prompt-submit-inject.sh" "PreToolUse:pre-tool-use-guard.sh" "Stop:stop-gate.sh" "PostToolUse:delegate-returned.sh"; do
  ev="${pair%%:*}"; script="${pair#*:}"
  # shellcheck disable=SC2016
  expected="bash \"\$CLAUDE_PROJECT_DIR/.claude/hooks/$script\""
  assert_eq "reconciliation/6" "$ev reaches its repo-local adapter exactly once" \
    "$(jq --arg e "$ev" --arg c "$expected" '[.hooks[$e][]?.hooks[]? | select(.command == $c)] | length' "$SETTINGS")" "1"
  [[ -x "$REPO_ROOT/.claude/hooks/$script" ]] \
    && pass "reconciliation/6" "$script exists and is executable" \
    || fail "reconciliation/6" "$script exists and is executable"
done
assert_eq "reconciliation/6" "delegate return matches Agent and Task" \
  "$(jq -r '.hooks.PostToolUse[] | select(any(.hooks[]?; .command | contains("delegate-returned.sh"))) | .matcher' "$SETTINGS")" "Agent|Task"
assert_eq "reconciliation/6" "repo-local spec edit validation remains reachable" \
  "$(jq '[.hooks.PostToolUse[] | select(.matcher == "Edit|Write|MultiEdit") | .hooks[] | select(.command | contains("spec/hooks/run-hook.sh"))] | length' "$SETTINGS")" "1"
assert_eq "reconciliation/6" "repo-local settings contain no duplicate commands per event" \
  "$(jq '[.hooks[] | [.[]?.hooks[]?.command] | length == (unique | length)] | all' "$SETTINGS")" "true"
for retired in plugin plugins/vibe factory-plugin flow/hooks/hooks.json; do
  [[ ! -e "$REPO_ROOT/$retired" && ! -L "$REPO_ROOT/$retired" ]] \
    && pass "reconciliation/6" "retired $retired stays absent" \
    || fail "reconciliation/6" "retired $retired stays absent"
done

echo "=== conductor reconciliation/6 — legacy settings merge compatibility ==="
d="$(mktmp)"; mkdir -p "$d/.claude"
printf '%s\n' '{"hooks":{"PostToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"echo user-post"}]}]},"permissions":{"allow":["Bash(ls:*)"]}}' > "$d/.claude/settings.json"
MERGE_SETTINGS="$REPO_ROOT/flow/scripts/merge-settings.sh"
rc=0
bash "$MERGE_SETTINGS" merge "$d" || rc=$?
bash "$MERGE_SETTINGS" merge "$d" || rc=$?
assert_eq "reconciliation/6" "direct legacy merge succeeds twice" "$rc" "0"
assert_eq "reconciliation/6" "merge preserves the user's PostToolUse group once" \
  "$(jq '[.hooks.PostToolUse[]?.hooks[]? | select(.command == "echo user-post")] | length' "$d/.claude/settings.json")" "1"
assert_eq "reconciliation/6" "merge adds one reachable Agent|Task return group" \
  "$(jq '[.hooks.PostToolUse[]? | select(.matcher == "Agent|Task") | .hooks[]? | select(.command | contains("delegate-returned.sh"))] | length' "$d/.claude/settings.json")" "1"
assert_eq "reconciliation/6" "merge adds no duplicate hook commands" \
  "$(jq '[.hooks[][]?.hooks[]?.command] | length == (unique | length)' "$d/.claude/settings.json")" "true"
rc=0; bash "$MERGE_SETTINGS" unmerge "$d" || rc=$?
assert_eq "reconciliation/6" "direct legacy unmerge succeeds" "$rc" "0"
assert_eq "reconciliation/6" "unmerge keeps only the user's PostToolUse hook" \
  "$(jq -r '[.hooks[][]?.hooks[]?.command] | join(",")' "$d/.claude/settings.json")" "echo user-post"
assert_eq "reconciliation/6" "unmerge keeps unrelated settings" \
  "$(jq -r '.permissions.allow[0]' "$d/.claude/settings.json")" "Bash(ls:*)"
rm -f "$d/.claude/settings.json"
rmdir "$d/.claude" "$d"

echo "=== results: $PASS passed, $FAIL failed ==="
[[ $FAIL -eq 0 ]]
