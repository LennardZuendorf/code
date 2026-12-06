const DISCOUNT_RATE = 0.1;

/**
 * Return the amount actually charged, in cents, after the standard discount.
 */
export function applyDiscount(cents) {
  if (!Number.isInteger(cents) || cents < 0) {
    throw new TypeError("cents must be a non-negative integer");
  }
  return Math.round(cents * (1 - DISCOUNT_RATE));
}
