#!/usr/bin/env bash
# tests/release-homebrew.sh — hermetic tests for scripts/release/homebrew.sh and the
# formula/tap templates it renders. Fixture tarballs and a throwaway git repo stand in
# for a real release and the real tap; nothing touches the network, Homebrew or the repo.
#
# Usage: bash tests/release-homebrew.sh
# Exit 0 = every check passed; 1 = at least one failed.
# The `cond && pass || fail` reporting idiom is intentional: pass()/fail() always return 0.
# shellcheck disable=SC2015
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
HB="$ROOT/scripts/release/homebrew.sh"
TPL="$ROOT/packaging/homebrew"
RUN_BASH="${BASH:-$(command -v bash)}"
SCRATCH="$(mktemp -d "${TMPDIR:-/tmp}/vibe-homebrew-test.XXXXXX")"
SCRATCH="$(cd "$SCRATCH" && pwd -P)"
trap 'rm -rf "$SCRATCH"' EXIT

PASS=0
FAIL=0
pass() { echo "  PASS [$1] $2"; PASS=$((PASS + 1)); }
fail() { echo "  FAIL [$1] $2"; FAIL=$((FAIL + 1)); }
has() { [[ "$1" == *"$2"* ]]; }

TRIPLES="aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl"
CARGO_VER="$(awk '/^\[/ { w = ($0 == "[workspace.package]") } w && /^version[ \t]*=/ { gsub(/^[^"]*"|".*$/, ""); print; exit }' "$ROOT/Cargo.toml")"
VER="$CARGO_VER"
RC_VER="$CARGO_VER-rc"
REPO="LennardZuendorf/vibe"
TAP="LennardZuendorf/tap"

echo "=== release-homebrew ==="
[[ -n "$CARGO_VER" ]] && pass "cargo-version" "workspace version is $CARGO_VER" || fail "cargo-version" "cannot read the workspace version"

# The tree must already carry the renderer and every template; fail early and loudly.
missing=0
for f in "$HB" "$TPL/Formula/vibe-kit.rb.in" "$TPL/README.md.in" "$TPL/verify.yml.in"; do
  [[ -f "$f" ]] || { fail "present" "missing ${f#"$ROOT"/}"; missing=1; }
done
[[ $missing -eq 0 ]] || { echo "=== results: $PASS passed, $FAIL failed ==="; exit 1; }
pass "present" "renderer and three templates exist"

sums_of() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }
digest() { sums_of "$1" | cut -d' ' -f1; }

make_dist() { # <dir> <version>
  local d="$1" v="$2" t
  mkdir -p "$d"
  for t in $TRIPLES; do
    printf 'fake tarball %s %s\n' "$v" "$t" >"$d/vibe-$v-$t.tar.gz"
  done
  (cd "$d" && sums_of vibe-*.tar.gz | LC_ALL=C sort -k2 >SHA256SUMS)
}
make_tap() { # <dir>
  mkdir -p "$1/Formula" "$1/.github/workflows"
  git -C "$1" init -q 2>/dev/null
}
run_hb() { OUT="$(sh "$HB" "$@" 2>&1)"; RC=$?; }

D1="$SCRATCH/dist"
make_dist "$D1" "$VER"

# ---- 1. a verified dist renders the formula ------------------------------------
T1="$SCRATCH/tap1"
make_tap "$T1"
run_hb "$D1" "$T1"
[[ $RC -eq 0 ]] && pass "render-ok" "renders a stable dist (exit 0)" || fail "render-ok" "exit $RC: $OUT"
for f in Formula/vibe-kit.rb README.vibe.md .github/workflows/verify-vibe.yml; do
  [[ -f "$T1/$f" ]] && pass "render-file" "wrote $f" || fail "render-file" "missing $f"
done
F1="$T1/Formula/vibe-kit.rb"
F1_TXT="$(cat "$F1" 2>/dev/null)"
has "$F1_TXT" "class VibeKit < Formula" && pass "formula-class" "formula class is VibeKit" || fail "formula-class" "no class"
if printf '%s\n' "$F1_TXT" | grep -q '^  version "'; then
  fail "formula-version" "explicit version stanza alongside a versioned URL"
elif has "$F1_TXT" "/download/v$VER/"; then
  pass "formula-version" "version $VER comes from the URL, no redundant stanza"
else
  fail "formula-version" "no v$VER URL"
fi
has "$F1_TXT" "https://github.com/$REPO" && pass "formula-homepage" "homepage points at $REPO" || fail "formula-homepage" "homepage wrong"
[[ "$(printf '%s\n' "$F1_TXT" | grep -c 'url "')" == 4 ]] && pass "formula-urls" "four url stanzas" || fail "formula-urls" "url count != 4"
[[ "$(printf '%s\n' "$F1_TXT" | grep -c 'sha256 "')" == 4 ]] && pass "formula-shas" "four sha256 stanzas" || fail "formula-shas" "sha256 count != 4"
[[ "$(printf '%s\n' "$F1_TXT" | grep -c 'on_arm do')" == 2 && "$(printf '%s\n' "$F1_TXT" | grep -c 'on_intel do')" == 2 ]] &&
  pass "formula-arch" "two on_arm and two on_intel blocks" || fail "formula-arch" "arch blocks wrong"
has "$F1_TXT" "on_macos do" && has "$F1_TXT" "on_linux do" && pass "formula-os" "separate macOS and Linux blocks" || fail "formula-os" "OS blocks missing"
has "$F1_TXT" 'bin.install "vibe"' && pass "formula-bin" "installs vibe into bin" || fail "formula-bin" "no bin.install"
has "$F1_TXT" 'bin.install_symlink "vibe" => "vibe-spec"' && pass "formula-link-spec" "creates vibe-spec symlink" || fail "formula-link-spec" "no vibe-spec symlink"
has "$F1_TXT" 'bin.install_symlink "vibe" => "vibe-flow"' && pass "formula-link-flow" "creates vibe-flow symlink" || fail "formula-link-flow" "no vibe-flow symlink"
has "$F1_TXT" 'Regexp.escape(version.to_s)' && pass "formula-test-version" "test asserts version.to_s against --version" || fail "formula-test-version" "test does not assert the version"
has "$F1_TXT" ':symlink?' && has "$F1_TXT" '.realpath' && pass "formula-test-links" "test asserts both symlinks resolve" || fail "formula-test-links" "test does not check symlink resolution"

# Every <url, sha256> pair must be exactly the fixture's asset and digest.
EXPECTED=""
for t in $TRIPLES; do
  EXPECTED="$EXPECTED$(printf '%s %s\n' \
    "https://github.com/$REPO/releases/download/v$VER/vibe-$VER-$t.tar.gz" \
    "$(digest "$D1/vibe-$VER-$t.tar.gz")")"$'\n'
done
PAIRS="$(awk '
  /url "/ { u = $0; sub(/.*url "/, "", u); sub(/".*/, "", u) }
  /sha256 "/ { s = $0; sub(/.*sha256 "/, "", s); sub(/".*/, "", s); if (u != "") { print u, s; u = "" } }
' "$F1" | LC_ALL=C sort)"
[[ "$PAIRS" == "$(printf '%s' "$EXPECTED" | LC_ALL=C sort)" ]] &&
  pass "formula-pairs" "all four url/sha256 pairs match the dist" || fail "formula-pairs" "pairs differ: $PAIRS"
has "$PAIRS" "aarch64-unknown-linux-musl.tar.gz" && has "$PAIRS" "x86_64-unknown-linux-musl.tar.gz" &&
  pass "formula-musl" "Linux uses the musl tarballs" || fail "formula-musl" "Linux does not use musl"

R1_TXT="$(cat "$T1/README.vibe.md" 2>/dev/null)"
has "$R1_TXT" "brew install $TAP/vibe-kit" && pass "readme-install" "README gives the brew install command" || fail "readme-install" "no install command"
has "$R1_TXT" "musl" && pass "readme-musl" "README states Linux uses musl builds" || fail "readme-musl" "README does not mention musl"
has "$R1_TXT" "vibe-spec" && has "$R1_TXT" "vibe-flow" && pass "readme-links" "README explains the compatibility symlinks" || fail "readme-links" "README omits symlinks"
if grep -q '{{' "$F1" "$T1/README.vibe.md" "$T1/.github/workflows/verify-vibe.yml"; then
  fail "no-placeholders" "a rendered file still contains {{"
else pass "no-placeholders" "no unrendered placeholders remain"; fi

V1_TXT="$(cat "$T1/.github/workflows/verify-vibe.yml" 2>/dev/null)"
has "$V1_TXT" "ruby -c Formula/vibe-kit.rb" && pass "verify-ruby" "verify workflow runs ruby -c" || fail "verify-ruby" "no ruby -c"
has "$V1_TXT" "brew audit --strict --online" && pass "verify-audit" "verify workflow audits online" || fail "verify-audit" "no audit"
has "$V1_TXT" "$TAP" && pass "verify-tap" "verify workflow names the tap" || fail "verify-tap" "tap name missing"
# ---- 1b. the tap check must be able to fail (vibe#168) ---------------------------
# `style and audit` is the tap's only signal. A step that exits 0 because brew is
# missing or the release host is unreachable is a SUCCESS check-run that inspected
# nothing — an instrument that cannot fail. Assert the escape hatches are gone and,
# stronger, that the extracted step bodies actually go red in both situations.
step_body() { # <workflow> <step name>: print the run: | body at its original indent
  awk -v want="$2" '
    $0 == "      - name: " want { instep = 1; next }
    instep && $0 == "        run: |" { inrun = 1; next }
    instep && /^      - / { instep = 0 }
    inrun {
      if ($0 == "") { print ""; next }
      if ($0 ~ /^          /) { print substr($0, 11); next }
      exit
    }
  ' "$1"
}

if printf '%s\n' "$V1_TXT" | grep -nE '^[[:space:]]*exit 0[[:space:]]*$' >/dev/null; then
  fail "verify-no-escape" "rendered workflow still exits 0 on a skipped check: $(printf '%s\n' "$V1_TXT" | grep -nE 'exit 0' | tr '\n' ' ')"
else
  pass "verify-no-escape" "no 'exit 0' escape hatch remains in the rendered workflow"
fi

W1="$T1/.github/workflows/verify-vibe.yml"
STYLE_BODY="$(step_body "$W1" "Tap style")"
AUDIT_BODY="$(step_body "$W1" "Audit stable metadata (online)")"
[[ -n "$STYLE_BODY" ]] && pass "verify-extract-style" "extracted the style step body" || fail "verify-extract-style" "could not extract the Tap style body"
[[ -n "$AUDIT_BODY" ]] && pass "verify-extract-audit" "extracted the audit step body" || fail "verify-extract-audit" "could not extract the audit body"

# A runner with no brew must be red, not green. The step body is run as-is with a
# PATH that cannot see brew; 127 is bash's 'command not found', so this cannot pass
# for an unrelated reason like an unset variable.
NOBREW="$SCRATCH/no-brew-bin"
mkdir -p "$NOBREW"
env -i PATH="$NOBREW" HOME="$SCRATCH" GITHUB_WORKSPACE="$SCRATCH" \
  "$RUN_BASH" -c "$STYLE_BODY" >"$SCRATCH/nobrew.out" 2>&1
RC=$?
[[ $RC -eq 127 ]] && pass "verify-style-red-without-brew" "style step exits 127 (brew: command not found), not 0" || fail "verify-style-red-without-brew" "rc=$RC with brew absent: $(tr '\n' ' ' <"$SCRATCH/nobrew.out")"

# The network leg: a fake brew/curl/sleep on PATH. curl always fails, so the retry
# loop must run out and exit non-zero; sleep is stubbed so the backoff costs nothing.
FKB="$SCRATCH/fake-bin"
mkdir -p "$FKB"
printf '#!/bin/sh\nexit 0\n' >"$FKB/brew"
printf '#!/bin/sh\nexit 0\n' >"$FKB/sleep"
printf '#!/bin/sh\nprintf "%%s\\n" "$*" >>"%s"\nexit 22\n' "$SCRATCH/curl.log" >"$FKB/curl"
chmod +x "$FKB/brew" "$FKB/sleep" "$FKB/curl"
: >"$SCRATCH/curl.log"
env -i PATH="$FKB:/usr/bin:/bin" HOME="$SCRATCH" TMPDIR="$SCRATCH" \
  "$RUN_BASH" -c "$AUDIT_BODY" >"$SCRATCH/nonet.out" 2>&1
RC=$?
[[ $RC -ne 0 ]] && pass "verify-audit-red-without-network" "audit step exits $RC when the release host is unreachable" || fail "verify-audit-red-without-network" "audit step exited 0 with no network"
has "$(cat "$SCRATCH/nonet.out")" "nothing was audited" && pass "verify-audit-says-nothing-ran" "failure names that nothing was audited" || fail "verify-audit-says-nothing-ran" "no diagnostic: $(tr '\n' ' ' <"$SCRATCH/nonet.out")"
[[ "$(wc -l <"$SCRATCH/curl.log" | tr -d ' ')" == "3" ]] && pass "verify-audit-retries-3" "probe is attempted three times before failing" || fail "verify-audit-retries-3" "curl ran $(wc -l <"$SCRATCH/curl.log" | tr -d ' ') times"

# Happy path: reachable host and a healthy brew must be green, and the audit must
# actually be invoked — otherwise the red above could come from a step that never
# reaches brew at all.
printf '#!/bin/sh\nexit 0\n' >"$FKB/curl"
printf '#!/bin/sh\nprintf "%%s\\n" "$*" >>"%s"\nexit 0\n' "$SCRATCH/brew.log" >"$FKB/brew"
chmod +x "$FKB/curl" "$FKB/brew"
: >"$SCRATCH/brew.log"
env -i PATH="$FKB:/usr/bin:/bin" HOME="$SCRATCH" TMPDIR="$SCRATCH" \
  "$RUN_BASH" -c "$AUDIT_BODY" >"$SCRATCH/happy.out" 2>&1
RC=$?
[[ $RC -eq 0 ]] && pass "verify-audit-green-when-reachable" "audit step exits 0 with a reachable host and healthy brew" || fail "verify-audit-green-when-reachable" "rc=$RC: $(tr '\n' ' ' <"$SCRATCH/happy.out")"
has "$(cat "$SCRATCH/brew.log")" "audit --strict --online" && pass "verify-audit-invoked" "brew audit --strict --online is actually run" || fail "verify-audit-invoked" "brew audit never ran: $(tr '\n' ' ' <"$SCRATCH/brew.log")"

# ---- one formula, one name -------------------------------------------------------
# The workflow checks exactly one formula. A rename that reaches the formula file, the
# path filter and ruby -c but not the audit target passes every other check here and
# fails only on a macos runner at release time, so tie every brew target back to the
# single Formula/<name>.rb the workflow is about.
FNAME="$(basename "$F1" .rb)"
WF_NAMES="$(printf '%s\n' "$V1_TXT" | grep -oE 'Formula/[A-Za-z0-9_.+-]+\.rb' |
  sed -e 's|^Formula/||' -e 's|\.rb$||' | LC_ALL=C sort -u)"
[[ "$WF_NAMES" == "$FNAME" ]] && pass "formula-name-refs" "workflow names only Formula/$FNAME.rb" ||
  fail "formula-name-refs" "workflow names: $(printf '%s' "$WF_NAMES" | tr '\n' ' ')"

# Formula named by each `brew <subcommand>` call in <text>; $tap/<name> and
# tap/<name>.rb are reduced to <name>.
brew_targets() { # <text> <subcommand>
  printf '%s\n' "$1" | awk -v cmd="$2" '
    {
      line = $0
      pat = "(^|[^[:alnum:]_-])brew[ \t]+" cmd "[ \t]+"
      while (match(line, pat)) {
        rest = substr(line, RSTART + RLENGTH)
        n = split(rest, a, /[ \t]+/)
        t = ""
        for (i = 1; i <= n; i++) {
          if (a[i] != "" && a[i] !~ /^-/) { t = a[i]; break }
        }
        gsub(/["`;]/, "", t)
        if (t != "") print t
        line = rest
      }
    }' | sed -e 's|.*/||' -e 's|\.rb$||'
}
AUDIT_TARGETS="$(brew_targets "$V1_TXT" audit)"
[[ -n "$AUDIT_TARGETS" ]] && pass "audit-target" "workflow has a brew audit target" || fail "audit-target" "no brew audit target"
TARGETS="$( { brew_targets "$V1_TXT" audit; brew_targets "$V1_TXT" style
  brew_targets "$V1_TXT" install; brew_targets "$V1_TXT" test
  brew_targets "$V1_TXT" upgrade; brew_targets "$R1_TXT" install
  brew_targets "$R1_TXT" upgrade; } | LC_ALL=C sort -u)"
[[ "$TARGETS" == "$FNAME" ]] && pass "formula-name-targets" "every brew target names $FNAME" ||
  fail "formula-name-targets" "brew targets: $(printf '%s' "$TARGETS" | tr '\n' ' ')"
[[ -f "$T1/Formula/$FNAME.rb" ]] && pass "formula-name-file" "Formula/$FNAME.rb exists" || fail "formula-name-file" "no Formula/$FNAME.rb"

# Re-running is idempotent: same bytes, still exit 0.
before="$(digest "$F1")"
run_hb "$D1" "$T1"
[[ $RC -eq 0 && "$(digest "$F1")" == "$before" ]] && pass "rerun" "re-rendering the same dist is idempotent" || fail "rerun" "rc=$RC or bytes changed"

# ---- 2. dry run -----------------------------------------------------------------
T2="$SCRATCH/tap-dry"
run_hb "$D1" "$T2" --dry-run
[[ $RC -eq 0 ]] && pass "dry-ok" "--dry-run exits 0" || fail "dry-ok" "exit $RC: $OUT"
has "$OUT" "class VibeKit < Formula" && pass "dry-prints" "--dry-run prints the formula" || fail "dry-prints" "formula not printed"
[[ ! -e "$T2" ]] && pass "dry-untouched" "--dry-run does not create the tap" || fail "dry-untouched" "dry run wrote to $T2"

# ---- 3. corrupt and missing inputs ----------------------------------------------
D2="$SCRATCH/dist-bad"
cp -R "$D1" "$D2"
awk 'NR == 1 { c = substr($1, 1, 1); $1 = (c == "0" ? "1" : "0") substr($1, 2) } { print }' OFS='  ' "$D2/SHA256SUMS" >"$D2/S.tmp" && mv "$D2/S.tmp" "$D2/SHA256SUMS"
T3="$SCRATCH/tap-bad"
make_tap "$T3"
run_hb "$D2" "$T3"
[[ $RC -ne 0 ]] && has "$OUT" "checksum mismatch" && pass "bad-hash" "a hash that does not match the tarball is refused" || fail "bad-hash" "rc=$RC $OUT"
[[ ! -e "$T3/Formula/vibe-kit.rb" ]] && pass "bad-hash-clean" "nothing is written on a mismatch" || fail "bad-hash-clean" "formula written anyway"

D3="$SCRATCH/dist-missing"
cp -R "$D1" "$D3"
rm -f "$D3/vibe-$VER-x86_64-apple-darwin.tar.gz"
run_hb "$D3" "$T3"
[[ $RC -ne 0 ]] && has "$OUT" "missing" && pass "missing-tarball" "a missing tarball is refused" || fail "missing-tarball" "rc=$RC $OUT"

D4="$SCRATCH/dist-nosums"
mkdir -p "$D4"
cp "$D1"/vibe-*.tar.gz "$D4/"
run_hb "$D4" "$T3"
[[ $RC -ne 0 ]] && has "$OUT" "SHA256SUMS" && pass "missing-sums" "a missing SHA256SUMS is refused" || fail "missing-sums" "rc=$RC $OUT"

D5="$SCRATCH/dist-extra"
cp -R "$D1" "$D5"
printf '%s  %s\n' "$(digest "$D1/vibe-$VER-aarch64-apple-darwin.tar.gz")" "vibe-$VER-riscv64-unknown-linux-musl.tar.gz" >>"$D5/SHA256SUMS"
run_hb "$D5" "$T3"
[[ $RC -ne 0 ]] && has "$OUT" "unexpected asset" && pass "extra-asset" "an unknown asset in SHA256SUMS is refused" || fail "extra-asset" "rc=$RC $OUT"

# ---- 4. prerelease gating --------------------------------------------------------
DRC="$SCRATCH/dist-rc"
make_dist "$DRC" "$RC_VER"
TRC="$SCRATCH/tap-rc"
make_tap "$TRC"
run_hb "$DRC" "$TRC"
[[ $RC -ne 0 ]] && has "$OUT" "prerelease" && pass "rc-refused" "a prerelease is refused without --allow-prerelease" || fail "rc-refused" "rc=$RC $OUT"
[[ ! -e "$TRC/Formula/vibe-kit.rb" ]] && pass "rc-clean" "nothing is written for a refused prerelease" || fail "rc-clean" "formula written"
run_hb "$DRC" "$TRC" --allow-prerelease
[[ $RC -eq 0 ]] && pass "rc-allowed" "--allow-prerelease renders it" || fail "rc-allowed" "rc=$RC $OUT"
FRC="$(cat "$TRC/Formula/vibe-kit.rb" 2>/dev/null)"
has "$FRC" "/download/v$RC_VER/" && pass "rc-formula" "the formula pins the prerelease tag" || fail "rc-formula" "wrong prerelease output"

# ---- 5. unknown placeholders -----------------------------------------------------
FR="$SCRATCH/fakeroot"
mkdir -p "$FR/scripts/release" "$FR/packaging/homebrew/Formula"
cp "$HB" "$FR/scripts/release/homebrew.sh"
cp "$TPL/Formula/vibe-kit.rb.in" "$FR/packaging/homebrew/Formula/"
cp "$TPL/README.md.in" "$FR/packaging/homebrew/"
cp "$TPL/verify.yml.in" "$FR/packaging/homebrew/"
printf '\n{{NOT_A_REAL_VALUE}}\n' >>"$FR/packaging/homebrew/README.md.in"
T4="$SCRATCH/tap-ph"
make_tap "$T4"
OUT="$(sh "$FR/scripts/release/homebrew.sh" "$D1" "$T4" 2>&1)"; RC=$?
[[ $RC -ne 0 ]] && has "$OUT" "unknown placeholder {{NOT_A_REAL_VALUE}}" && pass "unknown-placeholder" "an unknown placeholder is refused, not rendered empty" || fail "unknown-placeholder" "rc=$RC $OUT"
[[ ! -e "$T4/Formula/vibe-kit.rb" ]] && pass "unknown-clean" "nothing is written when a placeholder is unknown" || fail "unknown-clean" "formula written"

# ---- 6. usage and static checks --------------------------------------------------
run_hb
[[ $RC -eq 1 ]] && has "$OUT" "usage:" && pass "usage" "missing arguments print usage, exit 1" || fail "usage" "rc=$RC $OUT"
run_hb "$D1" "$T1" --bogus
[[ $RC -ne 0 ]] && pass "bad-option" "an unknown option is refused" || fail "bad-option" "accepted --bogus"
if command -v ruby >/dev/null 2>&1; then
  OUT="$(ruby -c "$F1" 2>&1)"; RC=$?
  [[ $RC -eq 0 ]] && pass "ruby-syntax" "ruby -c accepts the rendered formula" || fail "ruby-syntax" "$OUT"
else
  echo "  SKIP [ruby-syntax] ruby not installed"
fi
OUT="$(sh -n "$HB" 2>&1)"; RC=$?
[[ $RC -eq 0 ]] && pass "posix-sh" "the renderer parses as POSIX sh" || fail "posix-sh" "$OUT"
if command -v shellcheck >/dev/null 2>&1; then
  OUT="$(shellcheck "$HB" 2>&1)"; RC=$?
  [[ $RC -eq 0 ]] && pass "shellcheck" "the renderer is shellcheck-clean" || fail "shellcheck" "$OUT"
else echo "  SKIP [shellcheck] shellcheck not installed"; fi

echo "=== results: $PASS passed, $FAIL failed ==="
[[ $FAIL -eq 0 ]]
