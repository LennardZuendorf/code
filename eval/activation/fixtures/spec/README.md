# Orders Api

A small HTTP service for placing orders. It has no runtime dependencies, so it
starts with `node src/server.js`.

## Endpoints

- `POST /orders` — place one order. The body is `{"id": "...", "subtotalCents": 1200}`.
- `GET /health` — liveness probe.

## Layout

- `src/server.js` — the HTTP surface.
- `src/orders.js` — request handling.
- `src/checkout.js` — charging an order through the payment gateway.
- `src/pricing.js` — pricing rules.

## Tests

```bash
node --test
```
