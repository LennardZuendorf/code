---
type: hub
applies:
  - "contracts/**"
updated: 2026-11-29
---

# Cross-Tool Contracts — Tech

[tech.md](../tech.md)

Branch doc for the versioned contracts that bind persisted formats and the
host boundary: versioned files under `.vibe/`, tested byte-exact by
`contracts/run.sh`. Inside the product, concerns call each other through narrow
interfaces ([D52](../decisions/d52-one-product-four-concerns.md)); a file or a
host on the other side is where a contract applies.

## Notes

- [The contracts directory](contracts/contracts-dir.md) — layout and the additivity rule
- [Payload v1](contracts/contracts-payload.md) — provider payload files and the per-session ledger
- [Provider manifest v1](contracts/contracts-provider-manifest.md) — command and file sources, trust gate
- [Marker grammar v1](contracts/contracts-marker-grammar.md) — managed-block markers and rules
- [Spec JSON v1](contracts/contracts-spec-json.md) — the nine queries, required sets, plan and feature answers
- [Exit codes and versioning](contracts/contracts-exit-codes.md) — exit-code contract, release tags, compatibility
