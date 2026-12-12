---
type: tech
applies:
  - "install.sh"
  - "scripts/package-release.sh"
  - "scripts/release/homebrew.sh"
  - "packaging/homebrew/**"
  - ".github/**"
updated: 2026-12-12
---

# Distribution

Per [D52](../../decisions/d52-one-product-four-concerns.md) the product ships one `vibe`
artifact: one release train. Tag `v<Cargo workspace version>[-<prerelease>]` (prerelease tags
publish as GitHub prereleases; the first is `v0.4.0-rc`). Hand-written matrix, not
cargo-dist (R25): its `.tar.xz` and per-asset checksum defaults contradict the asset
contract below. Targets: `{x86_64,aarch64}-apple-darwin`,
`{x86_64,aarch64}-unknown-linux-musl`. No Windows.

**Asset contract** (read by `install.sh`, written by `scripts/package-release.sh`):
`vibe-<ver>-<triple>.tar.gz` holds an executable `vibe` (and `LICENSE`) at the archive
root; `SHA256SUMS` is `sha256sum` format, one line per tarball. `<ver>` is the tag
without `v`. The latest release is found through `releases/latest/download/SHA256SUMS`,
not the GitHub API.

`scripts/package-release.sh` owns packaging (`<ver> <triple> <bin> <outdir>`, `--merge`,
`--version-of`, `--cargo-version`, `--plan`). The workflow calls it verbatim, so
`tests/release-package.sh` tests the same code.

`.github/workflows/release.yml`: `plan` validates the tag against `Cargo.toml`; a matrix
builds and packages; a merge job writes `SHA256SUMS`; publish runs only for a tag push or a
`workflow_dispatch` that sets `dry_run=false` for an existing tag.

`clean-install.yml` fires on `release: published`; `brew-install.yml` is `workflow_dispatch`
only, because the tap renders after the release. The first proves the curl
path on ubuntu and macos without Rust: one-liner, `vibe install --all --dry-run`, `doctor`, a
second install and `uninstall`. The second runs `scripts/check-brew-install.sh`: cold tap on ubuntu and macos, `<tap>/vibe-kit`,
the tag-derived version and aliases, `brew test`, then a clean uninstall
([homebrew tap](rust-homebrew-tap.md)).

`install.sh` never registers agents; `vibe install` does, and records every action so
`vibe uninstall` reverses only what it recorded ([installer](../../areas/installer.md)).

## Homebrew tap
The publish job notifies the tap (`repository_dispatch`) instead of pushing; the tap renders
`packaging/homebrew/render` at the tag and auto-merges. A missing `HOMEBREW_TAP_TOKEN` or failed
dispatch fails the step ([homebrew tap](rust-homebrew-tap.md)).

## CI matrix

| Job | Runs |
|---|---|
| `rust-check` | fmt, clippy `-D warnings`, `cargo-deny` on the pinned 1.88 toolchain, so a local `cargo clippy` matches CI (the bash job holds `check`) |
| `rust-test` | unit + integration, 2 OS x stable + MSRV |
| `parity` | `crates/vibe-parity` vs. the frozen oracles |
| `shellcheck` | `install.sh`, `scripts/package-release.sh` and the retained hook scripts |
| `cross-smoke` | build all targets; `--version` under qemu for aarch64-linux |
| `port-order` | fails while TUI/signals code exists ahead of `GREEN.hard` |
| `release` | `release.yml` on tag |
