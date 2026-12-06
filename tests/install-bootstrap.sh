#!/usr/bin/env bash
# tests/install-bootstrap.sh — hermetic tests for the repo-root install.sh
# bootstrapper. A local `file://` directory plays the GitHub release
# (VIBE_RELEASE_BASE), `uname` is PATH-shimmed, nothing touches the network or
# the real HOME.
#
# Usage: bash tests/install-bootstrap.sh
# Exit 0 = every check passed; 1 = at least one failed.
# The `cond && pass || fail` reporting idiom is intentional: pass()/fail() always
# return 0, so fail never runs spuriously after pass.
# shellcheck disable=SC2015
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
INSTALL="$ROOT/install.sh"
SCRATCH="$(mktemp -d "${TMPDIR:-/tmp}/vibe-bootstrap.XXXXXX")"
SCRATCH="$(cd "$SCRATCH" && pwd -P)"
trap 'rm -rf "$SCRATCH"' EXIT
TRIPLE="x86_64-unknown-linux-musl"

PASS=0
FAIL=0
pass() { echo "  PASS [$1] $2"; PASS=$((PASS + 1)); }
fail() { echo "  FAIL [$1] $2"; FAIL=$((FAIL + 1)); }
check() { # <id> <desc> <command...>
  local id="$1" desc="$2"; shift 2
  if "$@" >/dev/null 2>&1; then pass "$id" "$desc"; else fail "$id" "$desc"; fi
}
has() { [[ "$1" == *"$2"* ]]; }
hasnt() { [[ "$1" != *"$2"* ]]; }

hash_cmd() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }

# Tools the bootstrapper may use; the no-hash-tool farm links these and nothing else.
BASE_TOOLS="sh uname mktemp tar gzip cp mv ln chmod mkdir rm grep sed cat dirname readlink cut tr head awk basename"
mkfarm() { # <dir> <uname-s> <uname-m> [extra tool...]: PATH dir with a fake uname
  local d="$1" s="$2" m="$3" t p; shift 3
  mkdir -p "$d"
  for t in $BASE_TOOLS "$@"; do
    [[ "$t" == uname ]] && continue
    p="$(command -v "$t" 2>/dev/null)" && ln -sf "$p" "$d/$t"
  done
  # shellcheck disable=SC2016 # the fake uname must expand $1 when it runs, not now
  printf '#!/bin/sh\ncase "$1" in -s) echo %s;; -m) echo %s;; *) echo %s;; esac\n' "$s" "$m" "$s" >"$d/uname"
  chmod +x "$d/uname"
}

# mkrelease <dir> <ver> <marker>: tarball + SHA256SUMS; the fake vibe prints "vibe <ver>-<marker>"
mkrelease() {
  local dir="$1" ver="$2" marker="$3" stage name
  stage="$SCRATCH/stage.$RANDOM"; mkdir -p "$stage/vibe-$ver-$TRIPLE" "$dir"
  printf '#!/bin/sh\necho "vibe %s-%s"\n' "$ver" "$marker" >"$stage/vibe-$ver-$TRIPLE/vibe"
  chmod +x "$stage/vibe-$ver-$TRIPLE/vibe"
  name="vibe-$ver-$TRIPLE.tar.gz"
  tar -czf "$dir/$name" -C "$stage" "vibe-$ver-$TRIPLE"
  (cd "$dir" && hash_cmd "$name" >>SHA256SUMS)
  rm -rf "$stage"
}

FARM="$SCRATCH/farm"; mkfarm "$FARM" Linux x86_64 sha256sum shasum
fresh() { # sets H (home), BIN, TMPD, OUT, RC for one run: fresh <release-dir> <args...>
  local rel="$1"; shift
  # A counter, not $RANDOM: two runs colliding on one home made "the installer
  # wrote nothing" fail on a leftover from the previous case. That flake blocked
  # merges twice (the bad-version loop). Deterministic uniqueness costs nothing.
  _fresh_n=$(( ${_fresh_n:-0} + 1 ))
  H="$SCRATCH/home.$_fresh_n"; TMPD="$SCRATCH/tmp.$_fresh_n"; mkdir -p "$H" "$TMPD"
  BIN="$H/bin"
  run_in "$rel" "$@"
}
run_in() { # <release-dir> <args...> (reuses H/BIN/TMPD)
  local rel="$1" a; shift
  for a in "$@"; do set -- "$@" "${a//@BIN@/$BIN}"; shift; done
  OUT="$(env -i HOME="$H" TMPDIR="$TMPD" PATH="$FARM" VIBE_RELEASE_BASE="file://$rel" "${SH:-sh}" "$INSTALL" "$@" 2>&1)"
  RC=$?
}
ls_count() { find "$1" -mindepth 1 2>/dev/null | wc -l | tr -d ' '; }

echo "--- bootstrap_installs_and_verifies"
REL1="$SCRATCH/rel1"; mkrelease "$REL1" 0.0.0-test one
for SH in sh dash; do
  command -v "$SH" >/dev/null 2>&1 || continue
  SH="$(command -v "$SH")"
  fresh "$REL1" --bin-dir @BIN@
  T="installs[$(basename "$SH")]"
  [[ $RC -eq 0 ]] && pass "$T" "exit 0" || { fail "$T" "exit $RC: $OUT"; }
  check "$T" "vibe is installed and executable" test -x "$BIN/vibe"
  [[ "$("$BIN/vibe" 2>&1)" == "vibe 0.0.0-test-one" ]] && pass "$T" "installed binary is the tarball's" || fail "$T" "wrong binary"
  check "$T" "vibe-spec symlinks to vibe" test "$(readlink "$BIN/vibe-spec")" = vibe
  check "$T" "vibe-flow symlinks to vibe" test "$(readlink "$BIN/vibe-flow")" = vibe
  has "$OUT" "next: vibe install" && pass "$T" "prints the next step" || fail "$T" "no next step: $OUT"
  has "$OUT" "not on PATH" && pass "$T" "warns when bin-dir is off PATH" || fail "$T" "no PATH warning: $OUT"
  [[ "$(ls_count "$TMPD")" == 0 ]] && pass "$T" "temp dir cleaned" || fail "$T" "temp dir left behind"
  [[ -z "$(find "$H" -mindepth 1 -not -path "$BIN" -not -path "$BIN/*")" ]] \
    && pass "$T" "writes only bin-dir under HOME" || fail "$T" "wrote outside bin-dir"
  [[ -z "$(find "$BIN" -name '.vibe.*')" ]] && pass "$T" "no staging file left" || fail "$T" "staging file left"
done
SH="sh"
fresh "$REL1" --version v0.0.0-test --bin-dir @BIN@
[[ $RC -eq 0 && -x "$BIN/vibe" ]] && pass "installs[version]" "explicit --version (v prefix) installs" || fail "installs[version]" "exit $RC: $OUT"
fresh "$REL1"
[[ $RC -eq 0 && -x "$H/.local/bin/vibe" ]] && pass "installs[default-dir]" "default bin-dir is ~/.local/bin" || fail "installs[default-dir]" "exit $RC: $OUT"

echo "--- bootstrap_bad_checksum_refuses_and_leaves_no_binary"
REL2="$SCRATCH/rel2"; mkrelease "$REL2" 0.0.0-test bad
sed 's/^[0-9a-f]\{8\}/00000000/' "$REL2/SHA256SUMS" >"$REL2/SHA256SUMS.new" && mv "$REL2/SHA256SUMS.new" "$REL2/SHA256SUMS"
fresh "$REL2" --bin-dir @BIN@
[[ $RC -ne 0 ]] && pass "bad-sum" "non-zero exit" || fail "bad-sum" "exit 0"
has "$OUT" "checksum" && pass "bad-sum" "says checksum" || fail "bad-sum" "no checksum message: $OUT"
[[ ! -e "$BIN/vibe" ]] && pass "bad-sum" "no binary installed" || fail "bad-sum" "binary exists"
[[ "$(ls_count "$TMPD")" == 0 ]] && pass "bad-sum" "temp dir cleaned" || fail "bad-sum" "temp dir left behind"

echo "--- bootstrap_unsupported_triple_one_line_error"
for pair in "FreeBSD x86_64" "Linux riscv64" "Darwin ppc"; do
  # shellcheck disable=SC2086 # deliberate split of "OS ARCH"
  set -- $pair
  mkfarm "$SCRATCH/farm.u" "$1" "$2"
  OLDFARM="$FARM"; FARM="$SCRATCH/farm.u"
  fresh "$REL1" --bin-dir @BIN@; FARM="$OLDFARM"
  lines="$(printf '%s\n' "$OUT" | wc -l | tr -d ' ')"
  [[ $RC -ne 0 && "$lines" == 1 ]] && pass "unsupported" "$1/$2: non-zero, one line" || fail "unsupported" "$1/$2: rc=$RC lines=$lines: $OUT"
  has "$OUT" "unsupported" && pass "unsupported" "$1/$2: says unsupported" || fail "unsupported" "$1/$2: $OUT"
  [[ ! -e "$BIN/vibe" ]] && pass "unsupported" "$1/$2: nothing installed" || fail "unsupported" "$1/$2: binary exists"
done

echo "--- bootstrap_rerun_upgrades_binary"
REL3="$SCRATCH/rel3"; mkrelease "$REL3" 0.0.0-test two
fresh "$REL1" --bin-dir @BIN@
run_in "$REL3" --bin-dir @BIN@
[[ $RC -eq 0 && "$("$BIN/vibe")" == "vibe 0.0.0-test-two" ]] && pass "rerun" "second run replaces the binary" || fail "rerun" "rc=$RC: $OUT"
check "rerun" "symlinks still point at vibe" test "$(readlink "$BIN/vibe-spec")" = vibe
[[ -z "$(find "$BIN" -name '.vibe.*')" ]] && pass "rerun" "no staging file left" || fail "rerun" "staging file left"
# Upgrading over a dev symlink replaces the link, never writes through it.
fresh "$REL1" --bin-dir @BIN@
printf '#!/bin/sh\necho dev\n' >"$H/dev-vibe"; chmod +x "$H/dev-vibe"; rm "$BIN/vibe"; ln -s "$H/dev-vibe" "$BIN/vibe"
run_in "$REL3" --bin-dir @BIN@
[[ $RC -eq 0 && ! -L "$BIN/vibe" && "$(cat "$H/dev-vibe")" == *dev* ]] && pass "rerun" "dev symlink replaced, target untouched" || fail "rerun" "rc=$RC: $OUT"

echo "--- bootstrap_never_replaces_foreign_symlink_target"
fresh "$REL1" --bin-dir @BIN@
rm -f "$BIN/vibe-spec" "$BIN/vibe-flow"
printf 'foreign\n' >"$H/other"; ln -s "$H/other" "$BIN/vibe-spec"
printf '#!/bin/sh\necho mine\n' >"$BIN/vibe-flow"
run_in "$REL1" --bin-dir @BIN@
[[ $RC -eq 0 ]] && pass "foreign" "still exits 0" || fail "foreign" "rc=$RC: $OUT"
[[ "$(readlink "$BIN/vibe-spec")" == "$H/other" ]] && pass "foreign" "foreign symlink kept" || fail "foreign" "foreign symlink replaced"
[[ "$(cat "$BIN/vibe-flow")" == *mine* && ! -L "$BIN/vibe-flow" ]] && pass "foreign" "foreign regular file kept" || fail "foreign" "foreign file replaced"
has "$OUT" "vibe-spec" && has "$OUT" "vibe-flow" && pass "foreign" "notes both skipped links" || fail "foreign" "no note: $OUT"

echo "--- bootstrap_rejects_malformed_version"
for v in "1.2" "1.2.3;id" "../1.2.3" "1.2.3/../x" "v" "latest" "1.2.3\$(id)" "1.2.3 4" "-1.2.3" $'1.2.3\nx' $'x\n1.2.3'; do
  fresh "$REL1" --version "$v" --bin-dir @BIN@
  [[ $RC -ne 0 && ! -e "$BIN/vibe" ]] && has "$OUT" "version" && pass "bad-version" "rejects '$v'" || fail "bad-version" "'$v' rc=$RC: $OUT"
done
fresh "$REL1" --version
[[ $RC -ne 0 ]] && pass "bad-version" "--version without a value fails" || fail "bad-version" "accepted"

echo "--- bootstrap_missing_hash_tool_refuses"
NOHASH="$SCRATCH/farm.nohash"; mkfarm "$NOHASH" Linux x86_64
OLDFARM="$FARM"; FARM="$NOHASH"
fresh "$REL1" --bin-dir @BIN@; FARM="$OLDFARM"
[[ $RC -ne 0 && ! -e "$BIN/vibe" ]] && has "$OUT" "sha256sum" && pass "no-hash" "refuses without sha256sum/shasum, no binary" || fail "no-hash" "rc=$RC: $OUT"

echo "--- bootstrap_pipe_mode"
H="$SCRATCH/home.pipe"; TMPD="$SCRATCH/tmp.pipe"; mkdir -p "$H" "$TMPD"; BIN="$H/bin"
OUT="$(cat "$INSTALL" | env -i HOME="$H" TMPDIR="$TMPD" PATH="$FARM" VIBE_RELEASE_BASE="file://$REL1" sh -s -- --bin-dir "$BIN" 2>&1)"; RC=$?
[[ $RC -eq 0 && "$("$BIN/vibe")" == "vibe 0.0.0-test-one" ]] && pass "pipe" "cat install.sh | sh -s -- … installs" || fail "pipe" "rc=$RC: $OUT"

echo "--- bootstrap_latest_resolves_from_sha256sums"
REL4="$SCRATCH/rel4"; mkrelease "$REL4" 0.9.9 latest
fresh "$REL4" --bin-dir @BIN@
[[ $RC -eq 0 && "$("$BIN/vibe")" == "vibe 0.9.9-latest" ]] && pass "latest" "version learned from SHA256SUMS" || fail "latest" "rc=$RC: $OUT"

echo "--- bootstrap_no_artifact_and_from_source"
REL5="$SCRATCH/rel5"; mkdir -p "$REL5"; : >"$REL5/SHA256SUMS"
fresh "$REL5" --bin-dir @BIN@
[[ $RC -ne 0 && "$(printf '%s\n' "$OUT" | wc -l | tr -d ' ')" == 1 ]] && has "$OUT" "--from-source" && pass "no-artifact" "one line suggesting --from-source" || fail "no-artifact" "rc=$RC: $OUT"
CARGO_FARM="$SCRATCH/farm.cargo"; mkfarm "$CARGO_FARM" Linux x86_64 sha256sum shasum
cat >"$CARGO_FARM/cargo" <<'EOF'
#!/bin/sh
root=; while [ $# -gt 0 ]; do [ "$1" = --root ] && root=$2; shift; done
mkdir -p "$root/bin" && printf '#!/bin/sh\necho "vibe from-source"\n' >"$root/bin/vibe" && chmod +x "$root/bin/vibe"
EOF
chmod +x "$CARGO_FARM/cargo"
OLDFARM="$FARM"; FARM="$CARGO_FARM"
fresh "$REL5" --from-source --bin-dir @BIN@; FARM="$OLDFARM"
[[ $RC -eq 0 && "$("$BIN/vibe")" == "vibe from-source" ]] && pass "from-source" "cargo fallback installs" || fail "from-source" "rc=$RC: $OUT"
fresh "$REL5" --from-source --bin-dir @BIN@
[[ $RC -ne 0 ]] && has "$OUT" "cargo" && pass "from-source" "no cargo: clear error" || fail "from-source" "rc=$RC: $OUT"

echo "--- bootstrap_hardening (fix round 1)"
# SHA256SUMS whose last line has no trailing newline still resolves.
REL6="$SCRATCH/rel6"; mkrelease "$REL6" 0.0.0-test nonl
printf '%s' "$(cat "$REL6/SHA256SUMS")" >"$REL6/SHA256SUMS.new" && mv "$REL6/SHA256SUMS.new" "$REL6/SHA256SUMS"
[[ "$(tail -c1 "$REL6/SHA256SUMS" | wc -l | tr -d ' ')" == 0 ]] && pass "no-newline" "precondition: no trailing newline" || fail "no-newline" "precondition"
fresh "$REL6" --bin-dir @BIN@
[[ $RC -eq 0 && "$("$BIN/vibe")" == "vibe 0.0.0-test-nonl" ]] && pass "no-newline" "one-line SHA256SUMS without newline installs" || fail "no-newline" "rc=$RC: $OUT"
# No curl/wget and a non-file base: the reason reaches stderr, exit 1.
H="$SCRATCH/home.nocurl"; TMPD="$SCRATCH/tmp.nocurl"; mkdir -p "$H" "$TMPD"
OUT="$(env -i HOME="$H" TMPDIR="$TMPD" PATH="$FARM" sh "$INSTALL" --bin-dir "$H/bin" 2>&1)"; RC=$?
[[ $RC -eq 1 && "$OUT" == *"curl or wget"* && ! -e "$H/bin/vibe" ]] && pass "no-curl" "no curl/wget: says so, exit 1, nothing installed" || fail "no-curl" "rc=$RC: $OUT"
# A relative --bin-dir is not redirected by an ambient CDPATH.
H="$SCRATCH/home.cdpath"; TMPD="$SCRATCH/tmp.cdpath"; mkdir -p "$H" "$TMPD" "$SCRATCH/cdp/rel"
OUT="$(cd "$H" && env -i HOME="$H" TMPDIR="$TMPD" PATH="$FARM" CDPATH="$SCRATCH/cdp" VIBE_RELEASE_BASE="file://$REL1" sh "$INSTALL" --bin-dir rel 2>&1)"; RC=$?
[[ $RC -eq 0 && -x "$H/rel/vibe" && ! -e "$SCRATCH/cdp/rel/vibe" ]] && pass "cdpath" "relative --bin-dir ignores CDPATH" || fail "cdpath" "rc=$RC: $OUT"

echo "--- bootstrap_misc"
fresh "$REL1" --help
[[ $RC -eq 0 ]] && has "$OUT" "--bin-dir" && has "$OUT" "--from-source" && pass "help" "--help prints usage" || fail "help" "rc=$RC: $OUT"
fresh "$REL1" --bogus
[[ $RC -ne 0 ]] && pass "args" "unknown flag fails" || fail "args" "accepted"
if command -v shellcheck >/dev/null 2>&1; then
  check "lint" "shellcheck -s sh install.sh" shellcheck -s sh "$INSTALL"
else
  echo "  SKIP [lint] shellcheck not installed"
fi
check "lint" "no bashisms / eval" bash -c "! grep -nE '(^|[;&|( ])eval |\\[\\[|<<<|^[[:space:]]*source ' '$INSTALL'"

echo ""
echo "=== results: $PASS passed, $FAIL failed ==="
[[ "$FAIL" -eq 0 ]]
