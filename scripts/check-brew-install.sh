#!/usr/bin/env bash
# check-brew-install.sh — prove the Homebrew path a release hands users actually works.
#
# `brew install LennardZuendorf/tap/vibe-kit` is the first install line in the README, and
# until this script existed no machine had ever run it from this repository: the formula was
# rendered from verified SHAs and handed to users untested. The tap's own workflow proves the
# tap parses and installs; this proves the *release*, end to end, from a cold tap:
#
#   1. the tap clones on this OS *and loads on every OS and architecture* — a sibling cask that
#      reaches for a macOS-only constant, or a sibling formula with no URL for arm64 Linux,
#      breaks the tap for every package in it (homebrew-tap#5, #6) and no workflow of ours
#      reported it;
#   2. the tap carries the version this tag names, then `brew install` puts that binary down;
#   3. `vibe --version` is the released version, and the multicall aliases are symlinks to it;
#   4. `brew test` passes;
#   5. `brew uninstall` leaves no alias behind, so an upgrade never finds a stale link.
#
# Usage (the release workflow calls this verbatim, so it is runnable and testable locally):
#   TAG=v0.5.0 bash scripts/check-brew-install.sh
#   TAG=v0.6.0 bash scripts/check-brew-install.sh --plan     # print the plan, touch nothing
#
# Environment:
#   TAG           required — the release tag; the asserted version is derived from it, never
#                 a literal (a literal turns the next bump into a red leg that reads like a
#                 regression).
#   TAP           default LennardZuendorf/tap
#   FORMULA       default vibe-kit (always used fully qualified: <TAP>/<FORMULA>)
#   TAP_URL       optional git URL to tap instead of the GitHub repository. CI never sets it;
#                 it exists so the gate can be pointed at a scratch tap to prove it fails.
#   WAIT_SECONDS  default 300 — how long to wait for the tap to carry TAG. `release.yml`
#                 publishes the release and pushes the formula seconds later, so a gate that
#                 starts on `release: published` can legitimately arrive before the tap moved.
#
# Exit 0 = the whole path works; 1 = it does not, and the log names the step that broke.
set -euo pipefail

TAP=${TAP:-LennardZuendorf/tap}
FORMULA=${FORMULA:-vibe-kit}
TAP_URL=${TAP_URL:-}
WAIT_SECONDS=${WAIT_SECONDS:-300}
POLL_INTERVAL=${POLL_INTERVAL:-10}
PLAN=0
case ${1:-} in
  --plan) PLAN=1 ;;
  '') ;;
  *) printf 'usage: TAG=<tag> %s [--plan]\n' "$0" >&2; exit 2 ;;
esac

note() { printf '==> %s\n' "$*"; }
die() {
  printf 'check-brew-install: %s\n' "$*" >&2
  exit 1
}

# --- the version comes from the tag -------------------------------------------------------
[ -n "${TAG:-}" ] || die 'TAG is required (the release tag, e.g. v0.6.0)'
# Same shape the release plan accepts: v<major>.<minor>.<patch>[-<prerelease>].
printf '%s\n' "$TAG" |
  grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z][0-9A-Za-z.-]*)?$' ||
  die "malformed tag: $TAG"
VERSION=${TAG#v}
QUALIFIED="$TAP/$FORMULA"

if [ "$PLAN" -eq 1 ]; then
  printf 'version=%s\n' "$VERSION"
  printf 'tap=%s\n' "$TAP"
  printf 'formula=%s\n' "$QUALIFIED"
  printf 'wait_seconds=%s\n' "$WAIT_SECONDS"
  exit 0
fi

# --- Homebrew present, and writable by the user running this -------------------------------
if ! command -v brew >/dev/null 2>&1; then
  # The uninstallers put brew outside PATH for non-login shells; look where it lands.
  for candidate in /home/linuxbrew/.linuxbrew/bin/brew /opt/homebrew/bin/brew /usr/local/bin/brew; do
    if [ -x "$candidate" ]; then
      eval "$("$candidate" shellenv)"
      break
    fi
  done
fi
command -v brew >/dev/null 2>&1 || die 'brew is not installed on this machine'
note "Homebrew $(brew --version | head -n 1) at $(brew --prefix)"

brew_prefix=$(brew --prefix)
brew_repo=$(brew --repository)
if [ ! -w "$brew_prefix" ]; then
  # Ubuntu runner images install Homebrew under the `linuxbrew` user; without this the gate
  # would fail on permissions and look like a vibe defect.
  note "$brew_prefix is not writable by $(id -un); taking it over"
  sudo -n chown -R "$(id -un)" "$brew_repo" "$brew_prefix" ||
    die "cannot write $brew_prefix and sudo is not available"
fi

# --- cold tap: the load itself is half the gate -------------------------------------------
# `brew tap` reads every formula and cask in the tap. A cask that references a macOS-only
# constant makes the tap fail on Linux *before* any install: that is homebrew-tap#5, and only
# a cold tap on Linux reports it. A warm cache would hide exactly this.
expected_tap_dir="$brew_repo/Library/Taps/$(printf '%s' "${TAP%%/*}" | tr '[:upper:]' '[:lower:]')/homebrew-${TAP##*/}"
note "cold tap: untapping $TAP and removing $expected_tap_dir"
brew untap "$TAP" --force >/dev/null 2>&1 || true
rm -rf "$expected_tap_dir"
[ ! -e "$expected_tap_dir" ] || die "could not remove $expected_tap_dir; the gate cannot prove a cold tap"

note "brew tap $TAP"
if [ -n "$TAP_URL" ]; then
  brew tap "$TAP" "$TAP_URL"
else
  brew tap "$TAP"
fi
tap_dir=$(brew --repo "$TAP") || die "brew --repo $TAP failed after a successful tap"
[ -d "$tap_dir" ] || die "tap directory missing after tap: $tap_dir"

# The tap must *load*: every file in it, on every OS and architecture, not only this runner's.
# `brew tap` alone stopped being that assertion when Homebrew went lazy — a sibling file that
# cannot be read (a cask reaching for a macOS-only constant on Linux; a formula with no URL for
# arm64 Linux; both were real, homebrew-tap#5 and #6) now surfaces only when something asks for
# it, and the first thing that asks is a user's install. `brew readall` is what asks — the same
# pass the tap's own verify workflow runs.
load_log=$(mktemp)
# Homebrew's tap trust (5.x+): an untrusted tap is *skipped*, not read, and skipping exits 0 —
# which would turn this assertion into one that cannot fail. Older Homebrew has no `trust`.
if brew commands --quiet 2>/dev/null | grep -qx trust; then
  brew trust --tap "$TAP" >/dev/null 2>&1 || true
fi
note "brew readall --os all --arch all $TAP"
if ! brew readall --os all --arch all "$TAP" >"$load_log" 2>&1; then
  cat "$load_log" >&2
  rm -f "$load_log"
  die "the tap does not load on every OS and architecture (see the errors above)"
fi
if grep -qi 'skipping' "$load_log"; then
  cat "$load_log" >&2
  rm -f "$load_log"
  die "brew readall skipped $TAP (untrusted), so the load assertion did not run"
fi
rm -f "$load_log"

# --- the tap must carry this release ------------------------------------------------------
# The release publishes first and pushes the formula right after, so wait rather than red the
# leg on an ordering race — but a tap that never follows is a real failure and must be red.
formula_file="$tap_dir/Formula/$FORMULA.rb"
formula_version() { [ -f "$1" ] && sed -n 's|.*/releases/download/v\([^/]*\)/.*|\1|p' "$1" | head -n 1; }
deadline=$(( $(date +%s) + WAIT_SECONDS ))
announced=0
while :; do
  carried=$(formula_version "$formula_file" || true)
  [ "$carried" = "$VERSION" ] && break
  if [ "$(date +%s)" -ge "$deadline" ]; then
    die "the tap carries ${carried:-nothing} for $FORMULA, not $VERSION (tag $TAG); the release did not reach the tap"
  fi
  if [ "$announced" -eq 0 ]; then
    note "tap carries ${carried:-nothing}, waiting up to ${WAIT_SECONDS}s for $VERSION"
    announced=1
  fi
  sleep "$POLL_INTERVAL"
  # Refresh the clone in place; re-tapping would throw away the cold-tap proof above.
  if git -C "$tap_dir" fetch -q origin main 2>/dev/null; then
    git -C "$tap_dir" reset -q --hard origin/main
  fi
done
note "tap carries $FORMULA $VERSION"

# --- install, and assert the version the tag names ---------------------------------------
note "brew install $QUALIFIED"
brew install "$QUALIFIED"

cellar_prefix=$(brew --prefix "$QUALIFIED")
installed=$(brew list --versions "$QUALIFIED" | awk '{print $2}')
[ "$installed" = "$VERSION" ] || die "brew installed $installed, the tag says $VERSION (tag $TAG)"

out=$("$cellar_prefix/bin/vibe" --version)
note "vibe --version: $out"
case $out in
  "vibe $VERSION" | "vibe $VERSION ("*) ;;
  *) die "vibe --version is '$out'; expected 'vibe $VERSION' from tag $TAG" ;;
esac

# --- the aliases are symlinks to that same binary ----------------------------------------
for name in vibe-spec vibe-flow vibekit; do
  alias_path="$cellar_prefix/bin/$name"
  [ -L "$alias_path" ] || die "$name is missing or not a symlink: $alias_path"
  cmp -s "$cellar_prefix/bin/vibe" "$alias_path" ||
    die "$name resolves to a different binary than vibe"
done
note 'aliases vibe-spec, vibe-flow and vibekit resolve to the installed vibe'

# --- brew test, then uninstall must not leave aliases behind -----------------------------
note "brew test $QUALIFIED"
brew test "$QUALIFIED"

note "brew uninstall $QUALIFIED"
brew uninstall "$QUALIFIED"
absent() { [ ! -e "$1" ] && [ ! -L "$1" ]; }
for name in vibe vibe-spec vibe-flow vibekit; do
  absent "$cellar_prefix/bin/$name" || die "uninstall left $cellar_prefix/bin/$name behind"
  absent "$brew_prefix/bin/$name" || die "uninstall left $brew_prefix/bin/$name behind"
done
[ ! -d "$(brew --cellar)/$FORMULA" ] || die "uninstall left the $FORMULA keg behind"

note "brew install path proven for $QUALIFIED $VERSION (tag $TAG)"
