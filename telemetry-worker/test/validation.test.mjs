import assert from "node:assert/strict";
import { test } from "node:test";
import { parseDays, readPulse, validatePulse } from "../src/validation.ts";

const pulse = {
  v: "0.13.7",
  os: "win11",
  renderer: "software",
  dist: "installer",
  period: { d: 1, w: 1, m: 0, n: 0 },
};

test("accepts only the specified version syntax, length and dimension values", () => {
  for (const v of ["0.0.0", "1.2.3-rc1", "1.2.3.4", "1.2.3-" + "a".repeat(18)]) {
    assert.equal(validatePulse({ ...pulse, v }).v, v);
  }
  for (const v of [42, null, "", "1.0", "1.0.0+", "1.0.0-rc.1", "v1.2.3", "1.2.3\n",
    "1.2.3-" + "a".repeat(19), ["1.2.3"]]) {
    assert.equal(validatePulse({ ...pulse, v }), null);
  }
  for (const field of ["os", "renderer", "dist"]) {
    for (const value of ["", "unknown", "OTHER", null, [pulse[field]], 1]) {
      assert.equal(validatePulse({ ...pulse, [field]: value }), null);
    }
  }
});

test("requires exactly four numeric bits and at least one contribution", () => {
  const zero = { d: 0, w: 0, m: 0, n: 0 };
  for (const key of Object.keys(zero)) {
    assert.ok(validatePulse({ ...pulse, period: { ...zero, [key]: 1 } }));
    for (const value of ["1", false, true, 0.5, -1, 2, null, undefined]) {
      assert.equal(validatePulse({ ...pulse, period: { ...pulse.period, [key]: value } }), null);
    }
  }
  for (const period of [zero, null, [], {}, { d: 1, m: 0, n: 1 }, { ...zero, d: 1, t: 0 }]) {
    assert.equal(validatePulse({ ...pulse, period }), null);
  }
});

test("limits the input list before deduplication and rejects any unknown flag", () => {
  assert.deepEqual(validatePulse(pulse).flags, []);
  assert.deepEqual(validatePulse({ ...pulse, flags: Array(10).fill("groups") }).flags, ["groups"]);
  for (const flags of ["groups", null, {}, [3], ["groups", "other"], Array(11).fill("groups")]) {
    assert.equal(validatePulse({ ...pulse, flags }), null);
  }
});

test("reads only Content-Type and cancels immediately on chunked overflow", async () => {
  let cancelled = false;
  const body = new ReadableStream({
    start(controller) {
      controller.enqueue(new Uint8Array(1024));
      controller.enqueue(new Uint8Array(1));
    },
    cancel() { cancelled = true; },
  });
  const headers = {
    get(name) {
      assert.equal(name.toLowerCase(), "content-type");
      return "application/json";
    },
  };
  const valid = new Response(JSON.stringify(pulse)).body;
  assert.deepEqual(await readPulse({ headers, body: valid }), { ...pulse, flags: [] });
  assert.equal(await readPulse({ headers, body }), 413);
  assert.ok(cancelled);
});

test("stats window accepts a single integer from 1 to 365 and defaults to 30", () => {
  for (const days of [1, 7, 30, 365]) {
    assert.equal(parseDays(new URLSearchParams({ days })), days);
  }
  assert.equal(parseDays(new URLSearchParams()), 30);
  for (const raw of ["", "0", "-1", "366", "3.5", "1e2", " 5", "7days", "5&days=10"]) {
    assert.equal(parseDays(new URLSearchParams("days=" + raw)), null);
  }
});
