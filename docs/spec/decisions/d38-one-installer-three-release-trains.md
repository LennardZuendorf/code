---
type: decision
updated: 2026-11-29
---

- **D38 — One installer, three release trains.** `install.sh` detects the platform, fetches signed per-tool binaries from GitHub Releases, falls back to `cargo install`. [D52](d52-one-product-four-concerns.md) retires the three-release-train framing. (Superseded: one installer and one release train. `install.sh` is a checksum-verifying bootstrapper for the one `vibe` binary; `vibe install` wires the agents. A `v<semver>` tag builds four targets through a hand-written matrix, not cargo-dist, whose `.tar.xz` and per-asset checksum defaults contradict the asset contract `vibe-<ver>-<triple>.tar.gz` + `SHA256SUMS`. See [distribution](../tech/rust/rust-distribution-ci.md), [installer](../areas/installer.md).)
