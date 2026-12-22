// Phones and tablets that are panels (/api/phones, rust/app/src/phones.rs): `store.get().phones`
// is what the server says of them, undefined until it was asked and null where there is no
// background app: whether they are let in (`on`), the port, a code that is open (`pairing`),
// where the next one's panel would be (`place`) and those known (`phones`).

import { get, post } from "./api.js";
import { store } from "./state.js";

export async function loadPhones() {
  try {
    store.set({ phones: await get("/api/phones") });
  } catch {
    // (no answer: as it was)
  }
  return store.get().phones;
}

/** "pair", "cancel", "rename", "remove", "on", "off" or "port"; rejects with why not. */
export async function phoneAction(action, more = {}) {
  const phones = await post("/api/phones", { action, ...more });
  store.set({ phones });
  return phones;
}

/** The phone panel `number` is (1: the first), or undefined. */
export const phoneOf = (number, phones = store.get().phones) => phones?.phones.find((phone) => phone.panel === number);
