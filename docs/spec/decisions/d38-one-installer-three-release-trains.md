---
type: decision
updated: 2026-11-29
---

- **D38 — One installer, three release trains.** `install.sh` detects the platform, fetches signed per-tool binaries from GitHub Releases, falls back to `cargo install`. [D52](d52-one-product-four-concerns.md) retires the three-release-train framing; release mechanics follow the installer slice.
