# vibe-parity

`vibe-parity` is the dev-only differential harness that holds the Rust ports to their frozen JS/bash oracles.

## What it owns

- Suite loading and execution (`suite.rs`, `harness.rs`): each case names an oracle argv, a candidate argv and a corpus class.
- Sandbox staging (`sandbox.rs`): stage, run the oracle, restage, run the candidate, then compare exit code, stdout bytes and every file left behind.
- The flow and spec corpora and their generators (`corpus_flow.rs`, `corpus_spec.rs`).
- Workspace structure checks (`workspace.rs`).
- Exit 0 when every run passes or is pinned, 1 on a failure, 2 on a usage or suite-load error.

## Siblings

It depends on `vibe-core` and runs `vibe-flow` and `vibe-spec` as candidate binaries, never as libraries. No release ships it.
