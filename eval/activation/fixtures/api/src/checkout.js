import { applyDiscount } from "./pricing.js";

/**
 * Charge one order. A gateway timeout is retried once: the first call may have
 * reached the gateway even though the response did not reach us.
 */
export async function charge(order, gateway) {
  const amount = applyDiscount(order.subtotalCents);
  const request = { orderId: order.id, amount };

  try {
    return await gateway.charge(request);
  } catch (err) {
    if (err.code !== "ETIMEDOUT") throw err;
    return gateway.charge(request);
  }
}
