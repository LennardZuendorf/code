#!/bin/sh
# Release packaging for the `vibe` binary. The release workflow calls this script verbatim,
# so every step is also runnable (and tested, tests/release-package.sh) locally.
#
#   package-release.sh <version> <triple> <vibe-binary> <outdir>
#       Writes <outdir>/vibe-<version>-<triple>.tar.gz (an executable `vibe` and LICENSE at the
#       archive root) and <outdir>/vibe-<version>-<triple>.tar.gz.sha256, one sha256sum line
#       "<64 hex>  <tarball name>" for the merge step.
#   package-release.sh --merge <version> <dir>
#       Verifies that <dir> holds all four tarballs plus their .sha256 parts for <version>, that
#       every recorded hash still matches its tarball, and writes <dir>/SHA256SUMS (sha256sum
#       format, one line per tarball sorted by name, trailing newline).
#   package-release.sh --version-of <tag-or-version>
#       Prints the validated artifact version (no leading "v"); exits 1 on a bad tag.
#   package-release.sh --cargo-version
#       Prints the [workspace.package] version from Cargo.toml.
#   package-release.sh --plan <event> <ref-name> <dry-run> <input-tag>
#       The release workflow's publish gate; prints tag=, version=, prerelease=, publish= lines.
#
# Version rule: the tag is v<cargo>[-<prerelease>], where <cargo> is the [workspace.package]
# version in Cargo.toml (e.g. tag v0.4.0-rc for Cargo version 0.4.0). The artifact version is the
# whole tag minus the "v" (0.4.0-rc), which is what `install.sh --version 0.4.0-rc` asks for.
# The release asset contract is documented in install.sh.
set -eu

TRIPLES='aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl'
ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)

die() { printf 'package-release: %s\n' "$*" >&2; exit 1; }
usage() {
  printf 'usage: package-release.sh <version> <triple> <vibe-binary> <outdir>\n'
  printf '       package-release.sh --merge <version> <dir>\n'
  printf '       package-release.sh --version-of <tag-or-version>\n'
  printf '       package-release.sh --cargo-version\n'
  printf '       package-release.sh --plan <event> <ref-name> <dry-run> <input-tag>\n'
}

cargo_version() {
  cargo=$(awk '
    /^\[/ { inws = ($0 == "[workspace.package]") }
    inws && /^version[ \t]*=/ { gsub(/^[^"]*"|".*$/, ""); print; exit }
  ' "$ROOT/Cargo.toml")
  [ -n "$cargo" ] || die "cannot read the workspace version from $ROOT/Cargo.toml"
}

# check_version <tag-or-version>: validates it against Cargo.toml, prints the artifact version.
check_version() {
  v=${1#v}
  # The character allowlist comes first: grep matches line by line, so a multi-line value
  # could otherwise pass on one line and smuggle the rest into a file name.
  case $v in ''|*[!0-9A-Za-z.+-]*) die "malformed version or tag: $1 (want v<major>.<minor>.<patch>[-<prerelease>])" ;; esac
  printf '%s\n' "$v" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z][0-9A-Za-z.-]*)?$' ||
    die "malformed version or tag: $1 (want v<major>.<minor>.<patch>[-<prerelease>])"
  cargo_version
  case $v in
    "$cargo"|"$cargo"-*) ;;
    *) die "tag $1 does not match the Cargo workspace version $cargo (want v$cargo or v$cargo-<prerelease>)" ;;
  esac
  printf '%s\n' "$v"
}

sha256() { # <file>: lowercase hex digest
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | cut -d' ' -f1
  else die "need sha256sum or shasum"; fi
}

known_triple() {
  for t in $TRIPLES; do [ "$t" = "$1" ] && return 0; done
  return 1
}

package() { # <version> <triple> <binary> <outdir>
  ver=$(check_version "$1"); triple=$2 bin=$3 out=$4
  known_triple "$triple" || die "unknown target triple: $triple (want one of: $TRIPLES)"
  if [ ! -f "$bin" ] || [ -L "$bin" ]; then die "not a regular file: $bin"; fi
  [ -x "$bin" ] || die "not executable: $bin"
  mkdir -p "$out" || die "cannot create $out"
  out=$(CDPATH='' cd -- "$out" && pwd)
  name=vibe-$ver-$triple.tar.gz
  stage=$(mktemp -d "${TMPDIR:-/tmp}/vibe-package.XXXXXX") || die "cannot create a temp dir"
  trap 'rm -rf "$stage"' EXIT
  mkdir "$stage/root"
  cp "$bin" "$stage/root/vibe" && chmod 755 "$stage/root/vibe"
  files=vibe
  if [ -f "$ROOT/LICENSE" ]; then cp "$ROOT/LICENSE" "$stage/root/LICENSE"; files="vibe LICENSE"; fi
  # COPYFILE_DISABLE keeps macOS tar from adding ._ AppleDouble entries. The tar is written to a
  # file first so its exit status is checked (a pipe would hide it). gzip -n drops the gzip
  # timestamp; the tar layer still carries file mtimes, so the bytes are not fully reproducible.
  # shellcheck disable=SC2086 # $files is a fixed, space-free list
  COPYFILE_DISABLE=1 tar -cf "$stage/pkg.tar" -C "$stage/root" $files || die "cannot create the archive for $name"
  gzip -n -c "$stage/pkg.tar" >"$stage/$name" || die "cannot compress $name"
  mv -f "$stage/$name" "$out/$name"
  sum=$(sha256 "$out/$name")
  printf '%s  %s\n' "$sum" "$name" >"$out/$name.sha256"
  printf 'packaged %s\n' "$out/$name"
}

merge() { # <version> <dir>
  ver=$(check_version "$1"); dir=$2
  [ -d "$dir" ] || die "not a directory: $dir"
  tmp=$(mktemp "$dir/.SHA256SUMS.XXXXXX") || die "cannot write to $dir"
  trap 'rm -f "$tmp"' EXIT
  for triple in $TRIPLES; do
    name=vibe-$ver-$triple.tar.gz
    [ -f "$dir/$name" ] || die "missing $name in $dir"
    [ -f "$dir/$name.sha256" ] || die "missing $name.sha256 in $dir"
    line=$(cat "$dir/$name.sha256")
    case $line in "$(sha256 "$dir/$name")  $name") ;; *) die "checksum part for $name does not match the tarball" ;; esac
    printf '%s\n' "$line" >>"$tmp"
  done
  # Every tarball in the directory must be one of the four, so a stray target never ships.
  for f in "$dir"/vibe-*.tar.gz; do
    [ -e "$f" ] || continue
    grep -Fxq -- "$(sha256 "$f")  $(basename -- "$f")" "$tmp" || die "unexpected tarball: $(basename -- "$f")"
  done
  LC_ALL=C sort -k2 "$tmp" >"$dir/SHA256SUMS" || die "cannot write $dir/SHA256SUMS"
  printf 'wrote %s\n' "$dir/SHA256SUMS"
}

# plan <event> <ref-name> <dry-run> <input-tag>: the release workflow's publish gate. Prints the
# lines the workflow appends to $GITHUB_OUTPUT. Only a tag push, or a dispatch whose dry_run is
# exactly "false" and that names an existing tag, publishes; anything else is a dry run.
plan() {
  event=$1 ref=$2 dry=$3 itag=$4 publish=false
  case $event in
    push) tag=$ref publish=true ;;
    workflow_dispatch)
      if [ -n "$itag" ]; then tag=$itag
      else
        [ "$dry" != false ] || die "a real run (dry_run=false) needs the tag input"
        cargo_version; tag=v$cargo # dry run of the selected ref, labelled with the Cargo version
      fi
      [ "$dry" != false ] || publish=true ;;
    *) die "unsupported event: $event" ;;
  esac
  ver=$(check_version "$tag")
  case $ver in *-*) pre=true ;; *) pre=false ;; esac
  printf 'tag=v%s\nversion=%s\nprerelease=%s\npublish=%s\n' "$ver" "$ver" "$pre" "$publish"
}

case ${1:-} in
  -h|--help) usage ;;
  --version-of) [ $# -eq 2 ] || { usage >&2; exit 1; }; check_version "$2" ;;
  --cargo-version) [ $# -eq 1 ] || { usage >&2; exit 1; }; cargo_version; printf '%s\n' "$cargo" ;;
  --plan) [ $# -eq 5 ] || { usage >&2; exit 1; }; plan "$2" "$3" "$4" "$5" ;;
  --merge) [ $# -eq 3 ] || { usage >&2; exit 1; }; merge "$2" "$3" ;;
  -*) usage >&2; exit 1 ;;
  *) [ $# -eq 4 ] || { usage >&2; exit 1; }; package "$1" "$2" "$3" "$4" ;;
esac
