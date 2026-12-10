---
type: tech
applies:
  - "packaging/homebrew/**"
  - "scripts/release/homebrew.sh"
  - "scripts/check-brew-install.sh"
  - "tests/release-homebrew.sh"
  - "tests/check-brew-install.sh"
  - ".github/workflows/brew-install.yml"
updated: 2026-12-10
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

## Prove the install

The tap's own workflow proves the tap parses and each package installs. It cannot prove *this
repository's release*: that the tap carries the version a tag names, that the aliases a user
gets are the ones we describe, and that the whole thing came from a cold tap on a machine with
nothing of this repo. `check-brew-install` does, on `release: published` for stable tags:

```sh
TAG=v0.6.0 bash scripts/check-brew-install.sh          # what brew-install.yml runs
TAG=v0.6.0 bash scripts/check-brew-install.sh --plan   # print the derived version, touch nothing
```

In order: validate the tag and derive the version from it (never a literal — a literal turns
the next bump into a red leg that reads like a regression); untap and delete the clone, then
`brew tap` from nothing, because a warm cache hides the load; `brew readall --os all --arch all`
over the tap — the same pass the tap's own verify workflow runs, because Homebrew loads taps
lazily and a sibling file that only fails on another OS/arch (a macOS-only constant, a formula
with no arm64-linux URL) surfaces for the first time in a user's install otherwise
(homebrew-tap#5, #6); wait up to
`WAIT_SECONDS` for the tap to carry the tag's version, since publish pushes the formula seconds
after the release goes public; `brew install <tap>/vibe-kit` and assert the installed version
and `vibe --version`; assert `vibe-spec`, `vibe-flow` and `vibekit` are symlinks to that binary;
`brew test`; `brew uninstall` and assert no alias or keg survives. The formula is always named
fully qualified, and no sibling package is installed: `shards-cli` refusing an arch is not a
vibe failure.

`TAP_URL` points the gate at a different git URL and exists so the gate can be proven to fail:
a scratch tap carrying a broken cask (or a version the tag does not name) must go red.
`tests/check-brew-install.sh` pins the gate's shape hermetically — trigger, hosts, cold tap,
fully-qualified names, tag-derived version.

## Formula

Four `url`/`sha256` pairs: macOS arm64/Intel, and Linux arm64/Intel from the static musl
tarballs. `bin.install "vibe"` plus `bin.install_symlink` for `vibe-spec`, `vibe-flow` and
`vibekit`, matching `install.sh`. `test do` asserts `vibe --version` equals `vibe <version>`
(a build revision suffix is allowed) and that the three aliases resolve to `bin/vibe`.

The tap's own workflow, in the tap repository, checks every package: `ruby -c`, then
`brew style`, `brew audit --strict` (`--online` for formulae), and an install and `brew test`
on each runner the package's `packages.json` platforms name. A runner without Homebrew fails
the style step, and an audit that cannot reach github.com fails rather than passing unverified.
