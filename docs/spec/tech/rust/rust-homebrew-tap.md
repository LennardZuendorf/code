---
type: tech
applies:
  - "packaging/homebrew/**"
  - "scripts/release/homebrew.sh"
  - "tests/release-homebrew.sh"
updated: 2026-12-06
---

# Homebrew Tap

One stable CLI formula, published into the shared tap `LennardZuendorf/homebrew-tap`
(`brew install LennardZuendorf/tap/vibe-kit`). No cask: vibe ships one binary.

## Publish

The `release` workflow's publish job renders and pushes the formula after the GitHub release
is public, for stable tags only:

```sh
sh scripts/release/homebrew.sh dist tap      # tap = a checkout of homebrew-tap
git -C tap add -- Formula/vibe-kit.rb        # the only path staged
git -C tap commit -m "chore: release vibe <ver>"
git -C tap push origin HEAD:main             # retried after a rebase, at most 3 attempts
```

The renderer re-verifies every tarball against `SHA256SUMS` before writing, takes the
version from the asset names (the tag minus `v`), and refuses a prerelease unless
`--allow-prerelease` — Homebrew's stable formula must not pin one. `--dry-run` prints the
formula and touches nothing. An unknown `{{VAR}}` is a hard error, never an empty string.
The workflow refuses to publish a formula older than the one the tap already carries, and
fails when `HOMEBREW_TAP_TOKEN` is unset. A failed tap update leaves the GitHub release intact;
re-run the publish job to retry.

## Tap ownership

The tap is shared. Its `packages.json`, `README.md`, `scripts/` and `.github/` belong to the
tap repository; its checker refuses stray files and any package whose homepage names another
project. Vibe writes exactly one file there:

| Path | Owner |
|---|---|
| `Formula/vibe-kit.rb` | vibe (rendered from `packaging/homebrew/Formula/vibe-kit.rb.in`) |
| `packages.json`, `README.md`, `scripts/`, `.github/` | the tap |
| `Formula/shards-cli.rb`, `Casks/shards.rb` | shards |

`tests/release-homebrew.sh` asserts that a render leaves every other tap file byte-identical
and creates no other file.

## Formula

Four `url`/`sha256` pairs: macOS arm64/Intel, and Linux arm64/Intel from the static musl
tarballs. `bin.install "vibe"` plus `bin.install_symlink` for `vibe-spec` and `vibe-flow`,
matching `install.sh`. `test do` asserts `vibe --version` equals `vibe <version>` and that
both symlinks resolve to `bin/vibe`.

The tap's own workflow, in the tap repository, checks every package: `ruby -c`, then
`brew style`, `brew audit --strict` (`--online` for formulae), and an install and `brew test`
on each runner the package's `packages.json` platforms name. A runner without Homebrew fails
the style step, and an audit that cannot reach github.com fails rather than passing unverified.
