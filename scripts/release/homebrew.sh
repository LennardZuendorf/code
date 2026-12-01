#!/bin/sh
# Render the vibe Homebrew formula, tap README and tap-side CI from a verified dist
# directory.
#
#   scripts/release/homebrew.sh <dist-dir> <tap-checkout> [--dry-run] [--allow-prerelease]
#
# <dist-dir> is the output of a published release: the four
# `vibe-<version>-<triple>.tar.gz` assets and `SHA256SUMS`, exactly as
# `scripts/package-release.sh --merge` writes them (see that script for the asset
# contract). The directory is read-only here: every tarball must exist, SHA256SUMS must
# list exactly the four known triples for one version, and every recorded digest must
# match the bytes on disk before anything is rendered.
#
# The version is taken from the asset names (the tag minus "v"). Homebrew's stable
# formula must not pin a prerelease, so a version with a prerelease suffix (0.4.0-rc)
# is refused unless --allow-prerelease is passed explicitly.
#
# Output, inside <tap-checkout>:
#   Formula/vibe-kit.rb                    the formula
#   README.vibe.md                     the tap-facing description
#   .github/workflows/verify-vibe.yml  the tap-side lint/audit workflow
#
# Sibling file names are deliberate. The tap is shared with shards-cli, whose renderer
# owns README.md and .github/workflows/verify.yml; rewriting either would delete that
# project's documentation and CI. `--dry-run` renders into a temp directory, prints the
# formula on stdout and leaves the tap untouched.
set -eu

TRIPLES='aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl'
RELEASE_REPOSITORY=LennardZuendorf/vibe
TAP_NAME=LennardZuendorf/tap
ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
TEMPLATES=$ROOT/packaging/homebrew

DIST=
TAP=
DRY_RUN=0
ALLOW_PRERELEASE=0

die() { printf 'homebrew: %s\n' "$*" >&2; exit 1; }

usage() {
  printf 'usage: homebrew.sh <dist-dir> <tap-checkout> [--dry-run] [--allow-prerelease]\n'
}

sha256() { # <file>: lowercase hex digest
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | cut -d' ' -f1
  else die "need sha256sum or shasum"; fi
}

sum_for() { # <sums-file> <asset-name>
  awk -v n="$2" '$2 == n { print $1; found = 1 } END { exit found ? 0 : 1 }' "$1"
}

parse_args() {
  for arg in "$@"; do
    case $arg in
      --dry-run) DRY_RUN=1 ;;
      --allow-prerelease) ALLOW_PRERELEASE=1 ;;
      -h|--help) usage; exit 0 ;;
      -*) usage >&2; die "unknown option: $arg" ;;
      *)
        if [ -z "$DIST" ]; then DIST=$arg
        elif [ -z "$TAP" ]; then TAP=$arg
        else usage >&2; die "unexpected argument: $arg"
        fi
        ;;
    esac
  done
  if [ -z "$DIST" ] || [ -z "$TAP" ]; then usage >&2; exit 1; fi
}

# read_dist <dist-dir>: validates SHA256SUMS and sets VERSION and SUMS.
read_dist() {
  dist=$1
  sums=$dist/SHA256SUMS
  [ -d "$dist" ] || die "not a directory: $dist"
  [ -f "$sums" ] || die "missing $sums (run package-release.sh --merge first)"

  VERSION=
  seen=
  lines=0
  while IFS= read -r line || [ -n "$line" ]; do
    lines=$((lines + 1))
    case $line in
      *'  '*) sum=${line%%  *}; name=${line#*  } ;;
      *) die "malformed SHA256SUMS line $lines: $line" ;;
    esac
    case $sum in ''|*[!0-9a-f]*) die "malformed sha256 in SHA256SUMS line $lines: $sum" ;; esac
    [ "${#sum}" -eq 64 ] || die "malformed sha256 in SHA256SUMS line $lines: $sum"
    matched=
    for triple in $TRIPLES; do
      case $name in
        vibe-*-"$triple".tar.gz)
          v=${name#vibe-}
          v=${v%-"$triple".tar.gz}
          matched=$triple
          ;;
      esac
    done
    [ -n "$matched" ] || die "SHA256SUMS lists an unexpected asset: $name"
    case " $seen " in *" $matched "*) die "SHA256SUMS lists $matched twice" ;; esac
    seen="$seen $matched"
    if [ -z "$VERSION" ]; then
      VERSION=$v
    elif [ "$v" != "$VERSION" ]; then
      die "SHA256SUMS mixes versions $VERSION and $v"
    fi
  done <"$sums"

  [ "$lines" -eq 4 ] || die "SHA256SUMS has $lines lines; want one per triple (4)"

  case $VERSION in ''|*[!0-9A-Za-z.+-]*) die "malformed version in SHA256SUMS: $VERSION" ;; esac
  printf '%s\n' "$VERSION" |
    grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z][0-9A-Za-z.-]*)?$' ||
    die "malformed version in SHA256SUMS: $VERSION (want <major>.<minor>.<patch>[-<prerelease>])"

  case $VERSION in
    *-*)
      [ "$ALLOW_PRERELEASE" -eq 1 ] ||
        die "refusing prerelease $VERSION: Homebrew's stable formula must not pin a prerelease (pass --allow-prerelease to override)"
      printf 'homebrew: note: rendering prerelease %s (explicitly allowed)\n' "$VERSION" >&2
      ;;
  esac

  for triple in $TRIPLES; do
    name=vibe-$VERSION-$triple.tar.gz
    [ -f "$dist/$name" ] || die "missing $dist/$name"
    want=$(sum_for "$sums" "$name") || want=
    [ -n "$want" ] || die "SHA256SUMS does not list $name"
    got=$(sha256 "$dist/$name")
    [ "$want" = "$got" ] || die "checksum mismatch for $name (SHA256SUMS says $want, file is $got)"
  done

  SUMS=$sums
  printf 'homebrew: verified %s v%s (4 tarballs, SHA256SUMS)\n' "$DIST" "$VERSION" >&2
}

sha_for() { sum_for "$SUMS" "vibe-$VERSION-$1.tar.gz"; }

put() { printf '%s=%s\n' "$1" "$2" >>"$VALUES"; }

# render <template-name> <output-path>
render() {
  template=$TEMPLATES/$1
  [ -f "$template" ] || die "missing template $template"
  awk -v values="$VALUES" '
    BEGIN {
      while ((getline line < values) > 0) {
        eq = index(line, "=")
        if (eq == 0) { print "homebrew: bad value line: " line > "/dev/stderr"; exit 2 }
        value[substr(line, 1, eq - 1)] = substr(line, eq + 1)
      }
    }
    {
      rest = $0; out = ""
      while (match(rest, /\{\{[A-Za-z0-9_]+\}\}/)) {
        key = substr(rest, RSTART + 2, RLENGTH - 4)
        if (!(key in value)) {
          printf "homebrew: unknown placeholder {{%s}} in %s\n", key, FILENAME > "/dev/stderr"
          exit 3
        }
        out = out substr(rest, 1, RSTART - 1) value[key]
        rest = substr(rest, RSTART + RLENGTH)
      }
      print out rest
    }' "$template" >"$2" || die "cannot render $1"
  if grep -q '{{' "$2"; then
    die "unrendered placeholder left in $1"
  fi
}

write_values() {
  base=https://github.com/$RELEASE_REPOSITORY/releases/download/v$VERSION
  : >"$VALUES"
  put VERSION "$VERSION"
  put RELEASE_REPOSITORY "$RELEASE_REPOSITORY"
  put TAP_NAME "$TAP_NAME"
  put MACOS_ARM_URL "$base/vibe-$VERSION-aarch64-apple-darwin.tar.gz"
  put MACOS_ARM_SHA "$(sha_for aarch64-apple-darwin)"
  put MACOS_INTEL_URL "$base/vibe-$VERSION-x86_64-apple-darwin.tar.gz"
  put MACOS_INTEL_SHA "$(sha_for x86_64-apple-darwin)"
  put LINUX_ARM_URL "$base/vibe-$VERSION-aarch64-unknown-linux-musl.tar.gz"
  put LINUX_ARM_SHA "$(sha_for aarch64-unknown-linux-musl)"
  put LINUX_INTEL_URL "$base/vibe-$VERSION-x86_64-unknown-linux-musl.tar.gz"
  put LINUX_INTEL_SHA "$(sha_for x86_64-unknown-linux-musl)"
}

render_all() { # <out-root>
  mkdir -p "$1/Formula" "$1/.github/workflows"
  render Formula/vibe-kit.rb.in "$1/Formula/vibe-kit.rb"
  render README.md.in "$1/README.vibe.md"
  render verify.yml.in "$1/.github/workflows/verify-vibe.yml"
}

parse_args "$@"

TMP=$(mktemp -d "${TMPDIR:-/tmp}/vibe-homebrew.XXXXXX") || die "cannot create a temp dir"
trap 'rm -rf "$TMP"' EXIT INT TERM
VALUES=$TMP/values

read_dist "$DIST"
write_values

if [ "$DRY_RUN" -eq 1 ]; then
  render_all "$TMP/out"
  printf 'homebrew: dry run: rendered 3 files for %s, tap untouched:\n' "$VERSION" >&2
  printf 'homebrew:   %s/Formula/vibe-kit.rb\n' "$TAP" >&2
  printf 'homebrew:   %s/README.vibe.md\n' "$TAP" >&2
  printf 'homebrew:   %s/.github/workflows/verify-vibe.yml\n' "$TAP" >&2
  cat "$TMP/out/Formula/vibe-kit.rb"
  exit 0
fi

[ -d "$TAP" ] || die "not a directory: $TAP"
[ -d "$TAP/.git" ] || die "not a git checkout: $TAP (the tap must be a checkout so the render can be reviewed and committed)"
[ -d "$TAP/Formula" ] || die "not a Homebrew tap checkout: $TAP/Formula is missing"

render_all "$TMP/out"
mkdir -p "$TAP/Formula" "$TAP/.github/workflows"
cp "$TMP/out/Formula/vibe-kit.rb" "$TAP/Formula/vibe-kit.rb"
cp "$TMP/out/README.vibe.md" "$TAP/README.vibe.md"
cp "$TMP/out/.github/workflows/verify-vibe.yml" "$TAP/.github/workflows/verify-vibe.yml"

printf 'homebrew: wrote %s/Formula/vibe-kit.rb\n' "$TAP"
printf 'homebrew: wrote %s/README.vibe.md\n' "$TAP"
printf 'homebrew: wrote %s/.github/workflows/verify-vibe.yml\n' "$TAP"
printf 'homebrew: next: review the diff in %s, commit, and push the tap\n' "$TAP" >&2
