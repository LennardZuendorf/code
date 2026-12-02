#!/bin/sh
# vibe bootstrapper: installs the prebuilt `vibe` binary and nothing else; it never
# configures agents and never runs the downloaded binary. Next step: `vibe install`.
#   curl -fsSL https://raw.githubusercontent.com/LennardZuendorf/vibe/main/install.sh | sh -s -- [--version V] [--bin-dir D] [--from-source]
#
# Release asset contract (the release workflow must publish exactly this):
#   vibe-<ver>-<triple>.tar.gz  one per target triple; <ver> is semver without "v"; the archive holds
#                               an executable `vibe` at its root or inside one top-level directory
#   SHA256SUMS                  sha256sum format, "<64 hex>  <asset>", one line per tarball
#   tag v<ver>: <releases>/download/v<ver>/<asset>; `latest` (no --version) reads
#   <releases>/latest/download/SHA256SUMS to learn <ver> from the tarball name (no GitHub API).
# VIBE_RELEASE_BASE: test/mirror override, a https/http/file URL of a directory holding the assets.
set -eu

REPO=https://github.com/LennardZuendorf/vibe
ver=latest bindir='' fromsrc=0 T='' tmpf=''
die() { printf 'vibe-install: %s\n' "$*" >&2; exit 1; }
cleanup() { [ -z "$tmpf" ] || rm -f "$tmpf"; [ -z "$T" ] || rm -rf "$T"; }
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
usage() { printf 'usage: install.sh [--version X.Y.Z] [--bin-dir DIR] [--from-source] [--help]\n  --from-source builds the repo default branch (or tag v<ver>), not the latest release\n'; }
okver() { case $1 in ''|*[!0-9A-Za-z.+-]*) return 1 ;; esac; printf '%s\n' "$1" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$'; }

while [ $# -gt 0 ]; do
  case $1 in
    --version|--bin-dir) [ $# -ge 2 ] || die "$1 needs a value"
      if [ "$1" = --version ]; then ver=${2#v}; okver "$ver" || die "malformed --version: $2"; else bindir=$2; fi
      shift 2 ;;
    --version=*) ver=${1#--version=}; ver=${ver#v}; okver "$ver" || die "malformed --version: $1"; shift ;;
    --bin-dir=*) bindir=${1#--bin-dir=}; shift ;;
    --from-source) fromsrc=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; die "unknown argument: $1" ;;
  esac
done
[ -n "$bindir" ] || { [ -n "${HOME:-}" ] || die "HOME is not set; pass --bin-dir"; bindir=$HOME/.local/bin; }

case "$(uname -s)/$(uname -m)" in
  Darwin/x86_64) triple=x86_64-apple-darwin ;;
  Darwin/arm64|Darwin/aarch64) triple=aarch64-apple-darwin ;;
  Linux/x86_64|Linux/amd64) triple=x86_64-unknown-linux-musl ;;
  Linux/aarch64|Linux/arm64) triple=aarch64-unknown-linux-musl ;;
  *) die "unsupported platform $(uname -s)/$(uname -m) (supported: macOS and Linux on x86_64 or aarch64)" ;;
esac

T=$(mktemp -d "${TMPDIR:-/tmp}/vibe-install.XXXXXX") || die "cannot create a temp dir"

fetch() { # <url> <dest>
  case $1 in
    file://*) cp "${1#file://}" "$2" ;;
    *) if command -v curl >/dev/null 2>&1; then
         curl -fsSL --proto-redir '=https' --retry 2 --connect-timeout 15 --max-time 300 -o "$2" "$1"
       elif command -v wget >/dev/null 2>&1; then wget -q -T 60 -O "$2" "$1"
       else return 1; fi ;;
  esac
}
sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  else shasum -a 256 "$1" | cut -d' ' -f1; fi
}
lookup() { # sets name and sum from SHA256SUMS: the `latest` tarball for $triple, or exactly vibe-$ver-$triple
  while read -r h f || [ -n "$h" ]; do f=${f#\*}
    case $f in vibe-*"-$triple.tar.gz") [ "$ver" = latest ] || [ "$f" = "vibe-$ver-$triple.tar.gz" ] || continue
      sum=$h name=$f; return 0 ;; esac
  done <"$T/SHA256SUMS"
  return 1
}

bin='' found=0
if [ -n "${VIBE_RELEASE_BASE:-}" ]; then base=${VIBE_RELEASE_BASE%/}
elif [ "$ver" = latest ]; then base=$REPO/releases/latest/download
else base=$REPO/releases/download/v$ver; fi
if fetch "$base/SHA256SUMS" "$T/SHA256SUMS" 2>/dev/null; then
  why="no release artifact for $triple"; lookup && found=1
else why="cannot fetch $base/SHA256SUMS (curl or wget is required for downloads)"; fi
if [ "$found" = 1 ]; then
  v=${name#vibe-}; v=${v%"-$triple.tar.gz"}
  okver "$v" || die "release lists a malformed asset name"
  printf '%s\n' "$sum" | grep -Eq '^[0-9a-f]{64}$' || die "release SHA256SUMS has a malformed entry for $name"
  command -v sha256sum >/dev/null 2>&1 || command -v shasum >/dev/null 2>&1 || die "need sha256sum or shasum to verify the download"
  fetch "$base/$name" "$T/$name" || die "download failed: $base/$name"
  [ "$(sha256 "$T/$name")" = "$sum" ] || die "checksum mismatch for $name; refusing to install"
  mkdir "$T/x"; tar -xzf "$T/$name" -C "$T/x" || die "cannot unpack $name"
  for c in "$T/x/vibe" "$T"/x/*/vibe; do
    if [ -f "$c" ] && [ ! -L "$c" ]; then bin=$c; break; fi
  done
  [ -n "$bin" ] || die "$name contains no vibe binary"
elif [ "$fromsrc" = 1 ]; then
  command -v cargo >/dev/null 2>&1 || die "$why and --from-source needs cargo (https://rustup.rs)"
  set -- --locked --git "$REPO"
  [ "$ver" = latest ] || set -- "$@" --tag "v$ver"
  cargo install "$@" vibe --root "$T/cargo" || die "cargo install failed"
  bin=$T/cargo/bin/vibe
else
  die "$why; rerun with --from-source to build with cargo"
fi

mkdir -p "$bindir" || die "cannot create $bindir"
bindir=$(CDPATH='' cd -- "$bindir" && pwd)
[ ! -d "$bindir/vibe" ] || die "$bindir/vibe is a directory"
tmpf=$(mktemp "$bindir/.vibe.XXXXXX") || die "cannot write to $bindir"
cat "$bin" >"$tmpf" || die "cannot write $tmpf"
chmod 755 "$tmpf"; mv -f "$tmpf" "$bindir/vibe" || die "cannot install $bindir/vibe"
tmpf=
printf 'installed %s\n' "$bindir/vibe"

for n in vibe-spec vibe-flow vibekit; do
  p=$bindir/$n
  if [ -L "$p" ]; then
    case $(readlink "$p") in vibe|"$bindir/vibe") continue ;; esac
    printf 'note: %s exists and is not a link to vibe; left untouched\n' "$p"
  elif [ -e "$p" ]; then
    printf 'note: %s exists and is not a link to vibe; left untouched\n' "$p"
  else ln -s vibe "$p"; fi
done

case ":${PATH:-}:" in *":$bindir:"*) ;; *) printf 'warning: %s is not on PATH; add it to your shell profile\n' "$bindir" ;; esac
printf 'next: vibe install\n'
