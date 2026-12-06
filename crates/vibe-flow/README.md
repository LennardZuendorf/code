# vibe-flow

`vibe-flow` is the flow half's core library and the `vibe-flow` compatibility binary: the cursor, the write policy and the 13-state machine.

## What it owns

- The cursor and the `.vibe/run/flow/` layout (`cursor.rs`, `runtime.rs`, `paths.rs`).
- The state machine (`machine.rs`) and the per-turn orders resolved from the flow skill (`orders.rs`).
- Write policy (`policy.rs`) and the hook gates for prompt inject, file guard and stop (`hook.rs`, `inject.rs`).
- Evidence receipts (`evidence.rs`), the transition ledger (`ledger.rs`) and the conductor surface (`status.rs`, `dispatch.rs`).
- Headless review with gate-bound evidence: `vibe-flow review` (`review/`, `cmd/review.rs`).
- Rendered flow content: the managed `AGENTS.md` block, doctrine and payload (`agents_md.rs`, `blocks.rs`, `doctrine.rs`).

## Siblings

It depends on `vibe-core` only. `vibe` embeds it behind `vibe flow`; the standalone `vibe-flow` binary is the same library behind an argv adapter.
