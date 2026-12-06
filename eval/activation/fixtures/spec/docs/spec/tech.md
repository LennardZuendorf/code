---
type: hub
scope: technical
children: []
updated: 2026-12-01
---

# Orders API — Technical

A dependency-free Node ESM service. `src/server.js` owns HTTP, `src/orders.js`
validates the request, `src/checkout.js` talks to the gateway and `src/pricing.js`
holds the pricing rules.

The gateway is injected so tests can substitute a fake. Retries happen inside
`charge`; the gateway's idempotency behaviour is not yet modelled.
