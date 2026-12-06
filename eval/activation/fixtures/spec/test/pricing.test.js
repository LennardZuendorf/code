import test from "node:test";
import assert from "node:assert/strict";
import { applyDiscount } from "../src/pricing.js";

test("applies the standard discount", () => {
  assert.equal(applyDiscount(1000), 900);
});

test("rejects a negative amount", () => {
  assert.throws(() => applyDiscount(-1), TypeError);
});
