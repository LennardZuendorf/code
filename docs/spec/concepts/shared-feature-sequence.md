---
type: concept
updated: 2026-11-29
---

# Shared feature sequence

Rows of the Feature Sequence that span every concern; delivery order and binary gates are in [the feature sequence](feature-sequence.md).

| Order | Feature | Concern | Deliverable | Test | Status | Starts when |
|---:|---|---|---|---|---|---|
| F3 | oracles-parity | all | Frozen `oracles/js`+`oracles/bash` + `MANIFEST.sha256`; generic `vibe-parity` differential harness; spec corpus classes with floors (flow classes land with F5) | Oracle byte change reddens CI; planted mutant confirmed via `git diff --numstat` also reddens it | DONE | — |
| F4 | workspace-core | all | Cargo workspace with `vibe-core`, `vibe-spec`, `vibe-parity` only (flow/instruct/signals crates arrive with their rows); MSRV 1.88; `cargo-deny` allowlist | Green matrix (3 OS × stable+MSRV); `cargo metadata` graph assertion | DONE | F2 |
| F21 | packaging | all | Host packaging: per supported host, the adapter files (manifests, skills, commands, agents, hooks, shim) that carry the one `vibe` CLI; `marketplace.json`; `doctor` capability checks — spec slice in the spec program | `claude plugin validate --strict`; shim exits 0 without binary | DONE | F8, F14, F19 |
| F22 | release-install | all | `cargo-dist` four targets for the one `vibe` artifact, `SHA256SUMS`; `install.sh` (platforms, uninstall, cargo fallback) — spec slice in the spec program | four verified artifacts; containerised platform matrix; uninstall restores | IN PROGRESS | F21 |
| F23 | retire-legacy | all | Delete `flow/engine/`, node tests, `build-plugin.sh`, old `install.sh` paths; `vibe-flow migrate`; spec slice deletes `spec/scripts/*.sh` | Full parity green; no `node` anywhere in hooks | NOT STARTED | F15, F20, F22 |
| F24 | doc-truth | all | README, CHANGELOG, root specs truth sweep; drift check covers every concern | `check-drift` green; stranger eval from a fresh non-git target | NOT STARTED | F23 |

**F21 is `DONE` and F22 is `IN PROGRESS`, not `NOT STARTED`.** [#141](https://github.com/LennardZuendorf/vibe/pull/141) shipped the per-host adapter packaging and the release pipeline, closing [#38](https://github.com/LennardZuendorf/vibe/issues/38) and [#39](https://github.com/LennardZuendorf/vibe/issues/39). F22 stays `IN PROGRESS` for one measurable reason: **no release has ever been published** — `gh release list` and the tags API both return 0, so `curl …/install.sh | sh` cannot fetch `SHA256SUMS` and exits 1 for every stranger. The pipeline exists and has never run; the day it publishes four artifacts, F22 is `DONE`.

The status cell in this table is a closed vocabulary — `DONE`, `IN PROGRESS`, or anything unrecognised reads as `NOT STARTED` (`crates/vibe-spec/src/drift.rs:68-86`). So the honest middle state has to be spelled in prose like this, not invented in the cell.
