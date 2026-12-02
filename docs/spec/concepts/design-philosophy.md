---
type: concept
updated: 2026-11-29
---

# Design Philosophy

1. **Files are the interface.** Specs, cursor, receipts, injected guidance and managed blocks are ordinary files any agent or tool can read and validate.
2. **Separate durability.** The spec tree is committed memory. Cursor, receipts and payloads are runtime state, local and disposable.
3. **One product, clear seams.** Concerns are modules with narrow interfaces and their own tests. Persisted formats and the host boundary are versioned contracts. Internal calls stay ordinary calls ([D52](../decisions/d52-one-product-four-concerns.md)).
4. **A neutral core.** The core holds what every concern needs, such as root resolution, atomic writes and marker grammar. It knows no concern's vocabulary. The `vibe` binary is the only crate that depends on `vibe-spec` and `vibe-flow`; core depends on neither.
5. **The writer is the gate.** The one state writer refuses an illegal or unconfirmed transition. Approval is a mechanism, not a convention.
6. **Observation beats claim.** Evidence is produced by the writer's own checks, bound to the exact candidate, and dies when the candidate changes.
7. **Guidance is budgeted and trigger-classed.** Injected text is split by when it applies, so live state never balloons the transcript.
8. **Enforce in code, explain in prose, never both.** A rule the guard enforces is shown in the guard's verdict, not preloaded as context.
9. **Hosts are adapters.** A host adapter translates files, verbs and hooks. It owns no workflow state and grants no authority.
10. **Replacements prove themselves.** New code that replaces old code is checked against the old behavior before it takes over.
