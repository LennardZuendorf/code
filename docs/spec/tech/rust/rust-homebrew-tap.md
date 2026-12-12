---
type: tech
applies:
  - "packaging/homebrew/**"
  - "scripts/release/homebrew.sh"
  - "scripts/check-brew-install.sh"
  - "tests/release-homebrew.sh"
  - "tests/check-brew-install.sh"
  - ".github/workflows/brew-install.yml"
updated: 2026-12-12
---

# Homebrew Tap

One stable CLI formula, published into the shared tap `LennardZuendorf/homebrew-tap`
(`brew install LennardZuendorf/tap/vibe-kit`). No cask: vibe ships one binary.

## Publish

Vibe does not push to the tap. After the GitHub release is public, for stable tags only, the
`release` workflow's publish job runs one `Notify the Homebrew tap` step: a `repository_dispatch`
(`event_type=release`, `client_payload[project]=LennardZuendorf/vibe`) to the tap, authenticated
by `HOMEBREW_TAP_TOKEN` as `GH_TOKEN`. The tap's reconciler then runs
`packaging/homebrew/render` at the release tag, writes `Formula/vibe-kit.rb` and auto-merges the
PR. A missing `HOMEBREW_TAP_TOKEN` or a failed dispatch fails the publish step loudly; the
release stays public and a re-run re-notifies. `scripts/release/homebrew.sh` stays as the engine: it re-verifies every tarball against `SHA256SUMS`, takes the version from
the tag, refuses a prerelease unless `--allow-prerelease`, and rejects an unknown `{{VAR}}`.
`tests/release-homebrew.sh` runs the notify step against a stub `gh`.

## Tap ownership

The tap is shared. Its `packages.json`, `README.md`, `scripts/` and `.github/` belong to the
tap repository; its checker refuses stray files and any package whose homepage names another
project. Vibe writes exactly one file there — `tests/release-homebrew.sh` asserts a render
leaves every other tap file byte-identical and creates no other file:

| Path | Owner |
|---|---|
| `Formula/vibe-kit.rb` | vibe (rendered from `packaging/homebrew/Formula/vibe-kit.rb.in`) |
| `packages.json`, `README.md`, `scripts/`, `.github/` | the tap |
| `Formula/shards-cli.rb`, `Casks/shards.rb` | shards |

## Prove the install

The tap's own workflow proves the tap parses and packages install; it cannot prove *this
repository's release*. `scripts/check-brew-install.sh` does, on `workflow_dispatch` only (a
release trigger raced the tap's reconciler) for a stable tag: tap from nothing, confirm the tap carries the tag's version
and loads on every OS and arch (`brew readall` — the failure homebrew-tap#5/#6 hid), install
`<tap>/vibe-kit`, assert `vibe --version` and the three aliases, `brew test`, then uninstall and
assert no alias survives. The version comes from the tag, never a literal, and `TAP_URL` points
the gate at a scratch tap to prove it can fail; `tests/check-brew-install.sh` pins that shape.

## Formula

Four `url`/`sha256` pairs: macOS arm64/Intel, Linux arm64/Intel from the static musl tarballs.
`bin.install "vibe"` plus `bin.install_symlink` for `vibe-spec`, `vibe-flow` and `vibekit`,
matching `install.sh`. `test do` asserts `vibe --version` equals `vibe <version>` (a build
revision suffix is allowed) and that the aliases resolve to `bin/vibe`; the tap's own workflow
runs `ruby -c`, `brew style`, `brew audit --strict` and that test on every platform it names.
