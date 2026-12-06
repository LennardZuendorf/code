---
type: tech
applies:
  - "packaging/homebrew/**"
  - "scripts/release/homebrew.sh"
  - "tests/release-homebrew.sh"
updated: 2026-12-05
---

# Homebrew Tap

One stable CLI formula, rendered after a release into the existing tap
`LennardZuendorf/homebrew-tap`, next to `shards-cli`. No cask: vibe ships one binary.

## Publish

```sh
gh release download v<ver> --dir dist        # the four tarballs + SHA256SUMS
sh scripts/release/homebrew.sh dist ../homebrew-tap
git -C ../homebrew-tap add Formula/vibe-kit.rb README.vibe.md .github/workflows/verify-vibe.yml
git -C ../homebrew-tap commit -m "vibe <ver>"
git -C ../homebrew-tap push
```

The renderer re-verifies every tarball against `SHA256SUMS` before writing, takes the
version from the asset names (the tag minus `v`), and refuses a prerelease unless
`--allow-prerelease` — Homebrew's stable formula must not pin one. `--dry-run` prints the
formula and touches nothing. An unknown `{{VAR}}` is a hard error, never an empty string.

## Tap files

| Path | Owner |
|---|---|
| `Formula/vibe-kit.rb` | vibe |
| `README.vibe.md` | vibe |
| `.github/workflows/verify-vibe.yml` | vibe |
| `Formula/shards-cli.rb`, `README.md`, `verify.yml`, `Casks/` | shards |

The tap is shared. Shards' renderer rewrites `README.md` and `verify.yml` wholesale, so
vibe uses sibling names; neither project's publish can delete the other's docs or CI.

## Formula

Four `url`/`sha256` pairs: macOS arm64/Intel, and Linux arm64/Intel from the static musl
tarballs. `bin.install "vibe"` plus `bin.install_symlink` for `vibe-spec` and `vibe-flow`,
matching `install.sh`. `test do` asserts `vibe --version` equals `vibe <version>` and that
both symlinks resolve to `bin/vibe`.

The tap workflow runs `ruby -c` always, then `brew style` and `brew audit --strict
--online`. Nothing in it reports success for work it did not do: a runner without
Homebrew fails the style step, and the online probe retries three times before failing,
because an audit that cannot reach github.com has verified nothing. It is rendered from
`packaging/homebrew/verify.yml.in`.
