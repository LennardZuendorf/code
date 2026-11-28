#!/usr/bin/env bash
# tests/release-package.sh — hermetic tests for scripts/package-release.sh (the release
# packaging the release workflow calls) and its contract with the install.sh bootstrapper.
# A shell-script fake `vibe` plays the binary; a file:// directory plays the GitHub release.
# Nothing touches the network, the real HOME or the repo tree.
#
# Usage: bash tests/release-package.sh
# Exit 0 = every check passed; 1 = at least one failed.
# The `cond && pass || fail` reporting idiom is intentional: pass()/fail() always return 0.
# shellcheck disable=SC2015
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
PKG="$ROOT/scripts/package-release.sh"
INSTALL="$ROOT/install.sh"
SCRATCH="$(mktemp -d "${TMPDIR:-/tmp}/vibe-relpkg.XXXXXX")"
SCRATCH="$(cd "$SCRATCH" && pwd -P)"
trap 'rm -rf "$SCRATCH"' EXIT

PASS=0
FAIL=0
pass() { echo "  PASS [$1] $2"; PASS=$((PASS + 1)); }
fail() { echo "  FAIL [$1] $2"; FAIL=$((FAIL + 1)); }
check() { # <id> <desc> <command...>
  local id="$1" desc="$2"; shift 2
  if "$@" >/dev/null 2>&1; then pass "$id" "$desc"; else fail "$id" "$desc"; fi
}
has() { [[ "$1" == *"$2"* ]]; }

TRIPLES="aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl"
CARGO_VER="$(awk '/^\[/ { w = ($0 == "[workspace.package]") } w && /^version[ \t]*=/ { gsub(/^[^"]*"|".*$/, ""); print; exit }' "$ROOT/Cargo.toml")"
RC_VER="$CARGO_VER-rc"

echo "=== release-package ==="
[[ -n "$CARGO_VER" ]] && pass "cargo-version" "workspace version is $CARGO_VER" || fail "cargo-version" "cannot read the workspace version"

# The fake binary prints its marker so install.sh's result is observable.
FAKE="$SCRATCH/fake-vibe"
printf '#!/bin/sh\necho "vibe %s"\n' "$CARGO_VER" >"$FAKE"
chmod +x "$FAKE"

run_pkg() { OUT="$(env -i PATH="$PATH" TMPDIR="$SCRATCH" sh "$PKG" "$@" 2>&1)"; RC=$?; }
sums_of() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }

# ---- 1. one target ---------------------------------------------------------------
D1="$SCRATCH/out1"
run_pkg "$RC_VER" x86_64-unknown-linux-musl "$FAKE" "$D1"
[[ $RC -eq 0 ]] && pass "pkg-ok" "packages an -rc version (exit 0)" || fail "pkg-ok" "exit $RC: $OUT"
TB="$D1/vibe-$RC_VER-x86_64-unknown-linux-musl.tar.gz"
[[ -f "$TB" ]] && pass "pkg-name" "tarball is vibe-<ver>-<triple>.tar.gz with the full tag version" || fail "pkg-name" "no $TB"
LIST="$(tar -tzf "$TB" 2>&1 | LC_ALL=C sort | tr '\n' ' ')"
[[ "$LIST" == "LICENSE vibe " ]] && pass "pkg-contents" "archive root holds exactly vibe and LICENSE" || fail "pkg-contents" "got: $LIST"
mkdir "$SCRATCH/x1" && tar -xzf "$TB" -C "$SCRATCH/x1"
[[ -f "$SCRATCH/x1/vibe" && -x "$SCRATCH/x1/vibe" && ! -L "$SCRATCH/x1/vibe" ]] && pass "pkg-exec" "vibe is a regular executable file" || fail "pkg-exec" "bad vibe entry"
[[ "$("$SCRATCH/x1/vibe" 2>&1)" == "vibe $CARGO_VER" ]] && pass "pkg-bytes" "archived binary is the one passed in" || fail "pkg-bytes" "binary differs"
PART="$(cat "$D1/vibe-$RC_VER-x86_64-unknown-linux-musl.tar.gz.sha256" 2>/dev/null)"
[[ "$PART" =~ ^[0-9a-f]{64}\ \ vibe-$RC_VER-x86_64-unknown-linux-musl\.tar\.gz$ ]] && pass "pkg-part" "checksum part is '<64 hex>  <name>'" || fail "pkg-part" "got: $PART"
[[ "$PART" == "$(cd "$D1" && sums_of "$(basename "$TB")")" ]] && pass "pkg-part-sum" "checksum part matches the tarball" || fail "pkg-part-sum" "hash mismatch"
run_pkg "$RC_VER" x86_64-unknown-linux-musl "$FAKE" "$D1"
[[ $RC -eq 0 ]] && pass "pkg-rerun" "packaging again into the same directory succeeds" || fail "pkg-rerun" "$OUT"
run_pkg "$CARGO_VER" aarch64-apple-darwin "$FAKE" "$SCRATCH/out-plain"
[[ -f "$SCRATCH/out-plain/vibe-$CARGO_VER-aarch64-apple-darwin.tar.gz" ]] && pass "pkg-plain" "stable version names the plain tarball" || fail "pkg-plain" "$OUT"
run_pkg "v$CARGO_VER" aarch64-apple-darwin "$FAKE" "$SCRATCH/out-v"
[[ -f "$SCRATCH/out-v/vibe-$CARGO_VER-aarch64-apple-darwin.tar.gz" ]] && pass "pkg-vtag" "a leading v is stripped from the tag" || fail "pkg-vtag" "$OUT"

# ---- 2. version / tag rules ------------------------------------------------------
MISMATCH="9.9.9"
run_pkg "$MISMATCH" x86_64-unknown-linux-musl "$FAKE" "$SCRATCH/out-bad"
[[ $RC -ne 0 ]] && has "$OUT" "does not match" && pass "ver-mismatch" "tag differing from the Cargo version is refused" || fail "ver-mismatch" "rc=$RC $OUT"
[[ ! -e "$SCRATCH/out-bad" ]] && pass "ver-mismatch-clean" "nothing is written on a mismatch" || fail "ver-mismatch-clean" "output dir created"
run_pkg "${CARGO_VER}0" x86_64-unknown-linux-musl "$FAKE" "$SCRATCH/out-bad"
[[ $RC -ne 0 ]] && pass "ver-prefix" "a version that only starts with the Cargo version is refused" || fail "ver-prefix" "accepted ${CARGO_VER}0"
NL=$'\n'
for bad in "" "latest" "0.4" "v" "$CARGO_VER-" "$CARGO_VER-rc;x" "$CARGO_VER+meta" "../$CARGO_VER" \
  "v$CARGO_VER-rc${NL}../../evil" "v$CARGO_VER-rc${NL}" "${NL}v$CARGO_VER" "$CARGO_VER-rc/x" "$CARGO_VER-rc x"; do
  run_pkg "$bad" x86_64-unknown-linux-musl "$FAKE" "$SCRATCH/out-bad"
  [[ $RC -ne 0 ]] && pass "ver-malformed" "refuses malformed version '${bad//$NL/\\n}'" || fail "ver-malformed" "accepted '${bad//$NL/\\n}'"
  run_pkg --version-of "$bad"
  [[ $RC -ne 0 ]] && pass "ver-malformed-of" "--version-of refuses '${bad//$NL/\\n}'" || fail "ver-malformed-of" "accepted '${bad//$NL/\\n}'"
done
[[ ! -e "$SCRATCH/out-bad" ]] && pass "ver-malformed-clean" "nothing is written for a malformed version" || fail "ver-malformed-clean" "output dir created"
run_pkg "$RC_VER" "x86_64-unknown-linux-musl${NL}" "$FAKE" "$SCRATCH/out-bad"
[[ $RC -ne 0 ]] && pass "bad-triple-nl" "a triple with a trailing newline is refused" || fail "bad-triple-nl" "accepted"
run_pkg --version-of "v$RC_VER"
[[ $RC -eq 0 && "$OUT" == "$RC_VER" ]] && pass "version-of" "--version-of v$RC_VER prints $RC_VER" || fail "version-of" "rc=$RC $OUT"
run_pkg --version-of "v$MISMATCH"
[[ $RC -ne 0 ]] && pass "version-of-bad" "--version-of refuses a mismatched tag" || fail "version-of-bad" "accepted"

# ---- 2b. publish gating (--plan <event> <ref-name> <dry-run> <input-tag>) -----------
plan_case() { # <id> <expect: refuse|true|false> <desc> <event> <ref> <dry> <tag>
  local id="$1" want="$2" desc="$3"; shift 3
  run_pkg --plan "$@"
  if [[ "$want" == refuse ]]; then
    [[ $RC -ne 0 && "$OUT" != *publish=* ]] && pass "$id" "$desc" || fail "$id" "rc=$RC $OUT"
  else
    [[ $RC -eq 0 && "$OUT" == *"publish=$want"* ]] && pass "$id" "$desc" || fail "$id" "rc=$RC $OUT"
  fi
}
plan_case plan-push true "push of v$RC_VER publishes" push "v$RC_VER" "" ""
plan_case plan-push-stable true "push of v$CARGO_VER publishes" push "v$CARGO_VER" "" ""
plan_case plan-dispatch-dry-tag false "dispatch dry_run=true with a tag does not publish" workflow_dispatch main true "v$RC_VER"
plan_case plan-dispatch-dry-notag false "dispatch dry_run=true without a tag does not publish" workflow_dispatch main true ""
plan_case plan-dispatch-real-tag true "dispatch dry_run=false with a tag publishes" workflow_dispatch main false "v$RC_VER"
plan_case plan-dispatch-real-notag refuse "dispatch dry_run=false without a tag is refused" workflow_dispatch main false ""
plan_case plan-push-mismatch refuse "push of a tag that mismatches Cargo.toml is refused" push "v$MISMATCH" "" ""
plan_case plan-dispatch-mismatch refuse "dispatch with a mismatched tag is refused" workflow_dispatch main false "v$MISMATCH"
plan_case plan-dispatch-empty-dry false "dispatch with an empty dry_run does not publish" workflow_dispatch main "" "v$RC_VER"
plan_case plan-dispatch-junk-dry false "dispatch with a non-false dry_run does not publish" workflow_dispatch main "False" "v$RC_VER"
plan_case plan-event refuse "an unknown event is refused" pull_request main true "v$RC_VER"
run_pkg --plan push "v$RC_VER" "" ""
[[ "$OUT" == "tag=v$RC_VER${NL}version=$RC_VER${NL}prerelease=true${NL}publish=true" ]] && pass "plan-outputs" "plan prints tag, version, prerelease, publish for \$GITHUB_OUTPUT" || fail "plan-outputs" "got: $OUT"
run_pkg --plan push "v$CARGO_VER" "" ""
has "$OUT" "prerelease=false" && pass "plan-stable" "a stable tag is not a prerelease" || fail "plan-stable" "got: $OUT"
run_pkg --plan workflow_dispatch main true ""
[[ "$OUT" == "tag=v$CARGO_VER${NL}version=$CARGO_VER${NL}prerelease=false${NL}publish=false" ]] && pass "plan-notag-label" "a dry run without a tag is labelled v<Cargo version>" || fail "plan-notag-label" "got: $OUT"
run_pkg --plan push "v$RC_VER${NL}../x" "" ""
[[ $RC -ne 0 ]] && pass "plan-multiline" "a multi-line tag is refused" || fail "plan-multiline" "accepted"

# ---- 3. input checks -------------------------------------------------------------
run_pkg "$RC_VER" riscv64-unknown-linux-musl "$FAKE" "$SCRATCH/out-bad"
[[ $RC -ne 0 ]] && has "$OUT" "unknown target triple" && pass "bad-triple" "unknown triple is refused" || fail "bad-triple" "rc=$RC $OUT"
cp "$FAKE" "$SCRATCH/noexec" && chmod -x "$SCRATCH/noexec"
run_pkg "$RC_VER" x86_64-unknown-linux-musl "$SCRATCH/noexec" "$SCRATCH/out-bad"
[[ $RC -ne 0 ]] && pass "bad-binary-noexec" "non-executable binary is refused" || fail "bad-binary-noexec" "accepted"
ln -s "$FAKE" "$SCRATCH/linkbin"
run_pkg "$RC_VER" x86_64-unknown-linux-musl "$SCRATCH/linkbin" "$SCRATCH/out-bad"
[[ $RC -ne 0 ]] && pass "bad-binary-symlink" "symlink binary is refused" || fail "bad-binary-symlink" "accepted"
run_pkg "$RC_VER" x86_64-unknown-linux-musl "$SCRATCH/missing" "$SCRATCH/out-bad"
[[ $RC -ne 0 ]] && pass "bad-binary-missing" "missing binary is refused" || fail "bad-binary-missing" "accepted"
run_pkg "$RC_VER" x86_64-unknown-linux-musl
[[ $RC -eq 1 ]] && has "$OUT" "usage:" && pass "usage" "wrong argument count prints usage, exit 1" || fail "usage" "rc=$RC $OUT"

# ---- 4. merge --------------------------------------------------------------------
# Each target has its own fake binary so the four tarballs differ.
REL="$SCRATCH/release"
for t in $TRIPLES; do
  printf '#!/bin/sh\necho "vibe %s"\n# %s\n' "$CARGO_VER" "$t" >"$SCRATCH/bin-$t"; chmod +x "$SCRATCH/bin-$t"
  run_pkg "$RC_VER" "$t" "$SCRATCH/bin-$t" "$REL"
  [[ $RC -eq 0 ]] || fail "merge-setup" "$t: $OUT"
done
run_pkg --merge "$RC_VER" "$REL"
[[ $RC -eq 0 ]] && pass "merge-ok" "merges four targets (exit 0)" || fail "merge-ok" "rc=$RC $OUT"
SUMS="$REL/SHA256SUMS"
[[ "$(wc -l <"$SUMS" | tr -d ' ')" == 4 ]] && pass "merge-lines" "SHA256SUMS has four lines" || fail "merge-lines" "$(cat "$SUMS" 2>&1)"
[[ "$(tail -c1 "$SUMS" | od -An -c | tr -d ' ')" == '\n' ]] && pass "merge-newline" "SHA256SUMS ends with a newline" || fail "merge-newline" "no trailing newline"
BADLINES="$(grep -Evc '^[0-9a-f]{64}  vibe-[0-9A-Za-z._-]+\.tar\.gz$' "$SUMS")"
[[ "$BADLINES" == 0 ]] && pass "merge-format" "every line is '<64 hex>  <asset name>'" || fail "merge-format" "$BADLINES malformed lines"
for t in $TRIPLES; do
  grep -q "  vibe-$RC_VER-$t.tar.gz\$" "$SUMS" && pass "merge-has" "lists the $t tarball" || fail "merge-has" "missing $t"
done
(cd "$REL" && if command -v sha256sum >/dev/null 2>&1; then sha256sum -c SHA256SUMS; else shasum -a 256 -c SHA256SUMS; fi) >/dev/null 2>&1 && pass "merge-verifies" "the platform checksum tool accepts SHA256SUMS" || fail "merge-verifies" "sha256 -c failed"
[[ "$(LC_ALL=C sort -k2 "$SUMS")" == "$(cat "$SUMS")" ]] && pass "merge-sorted" "lines are sorted by asset name" || fail "merge-sorted" "unsorted"

M2="$SCRATCH/m2"; cp -R "$REL" "$M2"; rm -f "$M2/SHA256SUMS" "$M2/vibe-$RC_VER-x86_64-apple-darwin.tar.gz"
run_pkg --merge "$RC_VER" "$M2"
[[ $RC -ne 0 ]] && has "$OUT" "missing" && [[ ! -e "$M2/SHA256SUMS" ]] && pass "merge-missing" "a missing target is refused, no SHA256SUMS written" || fail "merge-missing" "rc=$RC $OUT"
M3="$SCRATCH/m3"; cp -R "$REL" "$M3"; rm -f "$M3/SHA256SUMS"; printf 'x' >>"$M3/vibe-$RC_VER-x86_64-apple-darwin.tar.gz"
run_pkg --merge "$RC_VER" "$M3"
[[ $RC -ne 0 ]] && has "$OUT" "does not match" && pass "merge-tampered" "a tarball that differs from its part is refused" || fail "merge-tampered" "rc=$RC $OUT"
M4="$SCRATCH/m4"; cp -R "$REL" "$M4"; rm -f "$M4/SHA256SUMS"; cp "$M4/vibe-$RC_VER-x86_64-apple-darwin.tar.gz" "$M4/vibe-$RC_VER-riscv64-unknown-linux-musl.tar.gz"
run_pkg --merge "$RC_VER" "$M4"
[[ $RC -ne 0 ]] && has "$OUT" "unexpected tarball" && pass "merge-stray" "an extra tarball is refused" || fail "merge-stray" "rc=$RC $OUT"
run_pkg --merge "$MISMATCH" "$REL"
[[ $RC -ne 0 ]] && pass "merge-version" "merge refuses a mismatched version" || fail "merge-version" "accepted"

# ---- 5. install.sh consumes the result (the producer/consumer contract) ----------
BASE_TOOLS="sh uname mktemp tar gzip cp mv ln chmod mkdir rm grep sed cat dirname readlink cut tr head awk basename sha256sum shasum"
mkfarm() { # <dir> <uname-s> <uname-m>
  local d="$1" s="$2" m="$3" t p
  mkdir -p "$d"
  for t in $BASE_TOOLS; do
    p="$(command -v "$t" 2>/dev/null)" && ln -sf "$p" "$d/$t"
  done
  rm -f "$d/uname"
  # shellcheck disable=SC2016 # the fake uname must expand $1 when it runs
  printf '#!/bin/sh\ncase "$1" in -s) echo %s;; -m) echo %s;; *) echo %s;; esac\n' "$s" "$m" "$s" >"$d/uname"
  chmod +x "$d/uname"
}
install_for() { # <uname-s> <uname-m> <home> <install args...>; sets IOUT, IRC
  local s="$1" m="$2" h="$3"; shift 3
  mkfarm "$SCRATCH/farm.$s.$m" "$s" "$m"
  mkdir -p "$h" "$SCRATCH/itmp"
  IOUT="$(env -i HOME="$h" TMPDIR="$SCRATCH/itmp" PATH="$SCRATCH/farm.$s.$m" VIBE_RELEASE_BASE="file://$REL" sh "$INSTALL" "$@" 2>&1)"
  IRC=$?
}
for pair in "Linux x86_64 x86_64-unknown-linux-musl" "Linux aarch64 aarch64-unknown-linux-musl" "Darwin x86_64 x86_64-apple-darwin" "Darwin arm64 aarch64-apple-darwin"; do
  # shellcheck disable=SC2086 # three fixed words
  set -- $pair; s="$1" m="$2" t="$3"
  H="$SCRATCH/home-$t"
  install_for "$s" "$m" "$H" --version "$RC_VER" --bin-dir "$H/bin"
  if [[ $IRC -eq 0 && -x "$H/bin/vibe" && "$("$H/bin/vibe" 2>&1)" == "vibe $CARGO_VER" ]]; then
    # the marker comment in the fake binary proves the right per-target tarball was chosen
    grep -q "^# $t\$" "$H/bin/vibe" && pass "consume-$t" "install.sh --version $RC_VER installs the $t tarball" || fail "consume-$t" "wrong tarball chosen"
  else fail "consume-$t" "rc=$IRC $IOUT"; fi
  [[ -L "$H/bin/vibe-spec" && -L "$H/bin/vibe-flow" ]] && pass "consume-links-$t" "vibe-spec and vibe-flow symlinks created" || fail "consume-links-$t" "missing symlinks"
done
H="$SCRATCH/home-latest"
install_for Linux x86_64 "$H" --bin-dir "$H/bin"
[[ $IRC -eq 0 && -x "$H/bin/vibe" ]] && pass "consume-latest" "install.sh with no --version resolves the release from SHA256SUMS" || fail "consume-latest" "rc=$IRC $IOUT"
install_for Linux x86_64 "$SCRATCH/home-wrongver" --version "$CARGO_VER" --bin-dir "$SCRATCH/home-wrongver/bin"
[[ $IRC -ne 0 && ! -e "$SCRATCH/home-wrongver/bin/vibe" ]] && pass "consume-version-exact" "--version $CARGO_VER does not match the $RC_VER release" || fail "consume-version-exact" "rc=$IRC"

# Tamper with the tarball after SHA256SUMS was written: install.sh must refuse.
TREL="$SCRATCH/tampered"; cp -R "$REL" "$TREL"
printf 'tamper' >>"$TREL/vibe-$RC_VER-x86_64-unknown-linux-musl.tar.gz"
H="$SCRATCH/home-tamper"; mkfarm "$SCRATCH/farm.tamper" Linux x86_64; mkdir -p "$H"
TOUT="$(env -i HOME="$H" TMPDIR="$SCRATCH/itmp" PATH="$SCRATCH/farm.tamper" VIBE_RELEASE_BASE="file://$TREL" sh "$INSTALL" --version "$RC_VER" --bin-dir "$H/bin" 2>&1)"; TRC=$?
[[ $TRC -ne 0 ]] && has "$TOUT" "checksum mismatch" && [[ ! -e "$H/bin/vibe" ]] && pass "consume-tampered" "tampered tarball is refused, no binary written" || fail "consume-tampered" "rc=$TRC $TOUT"

# ---- 6. lint and workflow shape --------------------------------------------------
if command -v shellcheck >/dev/null 2>&1; then
  check "shellcheck" "scripts/package-release.sh is shellcheck-clean" shellcheck "$PKG"
else echo "  SKIP [shellcheck] shellcheck not installed"; fi
check "posix-sh" "scripts/package-release.sh has no bash-only syntax (dash parses it)" sh -n "$PKG"

REL_YML="$ROOT/.github/workflows/release.yml"
CI_YML="$ROOT/.github/workflows/clean-install.yml"
[[ -f "$REL_YML" ]] && pass "wf-release-exists" "release.yml exists" || fail "wf-release-exists" "missing release.yml"
[[ -f "$CI_YML" ]] && pass "wf-clean-exists" "clean-install.yml exists" || fail "wf-clean-exists" "missing clean-install.yml"
REL_TXT="$(cat "$REL_YML" 2>/dev/null)"; CI_TXT="$(cat "$CI_YML" 2>/dev/null)"
for t in $TRIPLES; do has "$REL_TXT" "$t" && pass "wf-triple" "release.yml builds $t" || fail "wf-triple" "release.yml lacks $t"; done
has "$REL_TXT" "scripts/package-release.sh" && pass "wf-uses-script" "release.yml calls scripts/package-release.sh" || fail "wf-uses-script" "script not called"
has "$REL_TXT" "cargo build --release --locked -p vibe --target" && pass "wf-build-cmd" "release.yml builds with --release --locked -p vibe --target" || fail "wf-build-cmd" "build command differs"
has "$REL_TXT" "dry_run" && has "$REL_TXT" "workflow_dispatch" && pass "wf-dry-run" "release.yml has a dry_run workflow_dispatch input" || fail "wf-dry-run" "no dry_run input"
[[ "$(printf '%s\n' "$REL_TXT" | grep -c 'contents: write')" == 1 ]] && pass "wf-write-once" "contents: write appears once (publish job only)" || fail "wf-write-once" "contents: write count != 1"
has "$REL_TXT" "package-release.sh --plan" && pass "wf-uses-plan" "release.yml gates publishing through package-release.sh --plan" || fail "wf-uses-plan" "plan logic not delegated to the script"
has "$REL_TXT" "inputs.tag || github.ref_name" && pass "wf-concurrency" "concurrency is keyed on the tag" || fail "wf-concurrency" "concurrency not keyed on the tag"
has "$CI_TXT" "workflow_dispatch" && has "$CI_TXT" "install.sh" && pass "wf-clean-shape" "clean-install.yml is dispatch-driven and runs install.sh" || fail "wf-clean-shape" "shape differs"
if command -v python3 >/dev/null 2>&1 && python3 -I -c 'import yaml' >/dev/null 2>&1; then
  for f in "$REL_YML" "$CI_YML"; do
    python3 -I -c 'import sys, yaml; yaml.safe_load(open(sys.argv[1]))' "$f" >/dev/null 2>&1 && pass "wf-yaml" "$(basename "$f") parses as YAML" || fail "wf-yaml" "$(basename "$f") is not valid YAML"
  done
else echo "  SKIP [wf-yaml] python3 with PyYAML not available"; fi

echo "=== results: $PASS passed, $FAIL failed ==="
[[ $FAIL -eq 0 ]]
