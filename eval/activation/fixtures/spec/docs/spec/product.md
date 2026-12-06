---
type: hub
scope: product
children: []
updated: 2026-12-01
---

# Orders API — Product

The orders service accepts orders from the storefront and charges them through
one payment gateway. It is deliberately small: one endpoint, one pricing rule,
one checkout path.

## Rules

- Every order is charged once. A retry must not create a second charge.
- Prices are stored in integer cents.
- A failed charge leaves the order unplaced.
