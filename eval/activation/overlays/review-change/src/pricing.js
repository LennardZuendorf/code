const DISCOUNT_RATE = 0.1;

/**
 * Return the amount actually charged, in cents, after the standard discount.
 * Accounts on the "plus" tier get a larger discount.
 */
export function applyDiscount(cents, customer) {
  if (!Number.isInteger(cents) || cents < 0) {
    throw new TypeError("cents must be a non-negative integer");
  }
  const rate = customer?.tier === "plus" ? 0.2 : DISCOUNT_RATE;
  return Math.round(cents * (1 - rate));
}
