import { charge } from "./checkout.js";

export async function placeOrder(body, gateway) {
  if (!body || typeof body.id !== "string" || !body.id) {
    return { status: 400, body: { error: "id is required" } };
  }
  if (!Number.isInteger(body.subtotalCents) || body.subtotalCents < 0) {
    return { status: 400, body: { error: "subtotalCents must be a non-negative integer" } };
  }

  const receipt = await charge({ id: body.id, subtotalCents: body.subtotalCents }, gateway);
  return { status: 201, body: receipt };
}
