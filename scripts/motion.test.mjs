import assert from "node:assert/strict";
import { afterEach, beforeEach, test } from "node:test";
import { applyMotion, isReducedMotion, paintMotion, storedMotion, systemMotion } from "../src/lib/motion.ts";

const KEY = "ruddy:motion";
const store = new Map();
globalThis.localStorage = {
  getItem: (k) => (store.has(k) ? store.get(k) : null),
  setItem: (k, v) => store.set(k, String(v)),
  removeItem: (k) => store.delete(k),
};

/** A page on a system that reduces motion, or does not. */
function page(reduced) {
  globalThis.window = { matchMedia: (query) => ({ matches: reduced && query === "(prefers-reduced-motion: reduce)" }) };
  globalThis.document = { documentElement: { dataset: {} } };
  return globalThis.document.documentElement.dataset;
}

function noPage() {
  delete globalThis.window;
  delete globalThis.document;
}

beforeEach(() => store.clear());
afterEach(noPage);

test("only Full and Reduced are kept choices", () => {
  assert.equal(storedMotion(), null);
  for (const kept of ["full", "reduced"]) {
    store.set(KEY, kept);
    assert.equal(storedMotion(), kept);
  }
  for (const odd of ["", "system", "FULL", "null"]) {
    store.set(KEY, odd);
    assert.equal(storedMotion(), null, odd);
  }
});

test("without a choice the page wears the system's motion", () => {
  for (const reduced of [true, false]) {
    const worn = page(reduced);
    const now = reduced ? "reduced" : "full";
    assert.equal(systemMotion(), now);
    applyMotion(null);
    assert.equal(worn.motion, now);
    assert.equal(isReducedMotion(), reduced);
  }
});

test("a choice wins over the system, both ways", () => {
  let worn = page(true);
  applyMotion("full");
  assert.equal(worn.motion, "full");
  assert.equal(isReducedMotion(), false);

  worn = page(false);
  applyMotion("reduced");
  assert.equal(worn.motion, "reduced");
  assert.equal(isReducedMotion(), true);
});

test("before anything is painted the system is asked", () => {
  page(true);
  assert.equal(isReducedMotion(), true);
  paintMotion("full");
  assert.equal(isReducedMotion(), false);
});

test("with no page, motion is full and painting does nothing", () => {
  noPage();
  assert.equal(systemMotion(), "full");
  assert.equal(isReducedMotion(), false);
  applyMotion("reduced");
  globalThis.window = {};
  assert.equal(systemMotion(), "full");
  assert.equal(isReducedMotion(), false);
});
