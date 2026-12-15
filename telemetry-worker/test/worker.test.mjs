import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { readFile } from "node:fs/promises";
import { after, before, beforeEach, test } from "node:test";
import { build } from "esbuild";
import { Miniflare } from "miniflare";
import { recordPulse, readStats } from "../src/db.ts";
import { calendar } from "../public/admin/model.js";

const token = randomBytes(32).toString("hex");
const origin = "https://telemetry.test";
const pulse = {
  v: "0.13.7", os: "win11", renderer: "software", dist: "installer",
  flags: ["groups", "everything", "groups"],
  period: { d: 1, w: 1, m: 0, n: 0 },
};

const bundle = await build({
  entryPoints: ["src/index.ts"], format: "esm", bundle: true, write: false,
});
function runtime(secret) {
  const env = { DB: { type: "d1", id: "DB" } };
  if (secret) env.STATS_API_TOKEN = { type: "text", value: secret };
  const config = {
    name: "velo-telemetry", compatibilityDate: "2026-12-01", env,
    manifest: {
      mainModule: "worker.mjs",
      modules: { "worker.mjs": { type: "esm", contents: bundle.outputFiles[0].text } },
    },
  };
  return new Miniflare({ workers: [{ config }], cf: false, enableDevRegistry: false });
}
const mf = runtime(token);
let db;

before(async () => {
  db = await mf.getD1Database("DB");
  const sql = await readFile("migrations/0001_init.sql", "utf8");
  const statements = sql.split(";").map((s) => s.trim()).filter(Boolean);
  await db.batch(statements.map((s) => db.prepare(s)));
});
beforeEach(async () => {
  await db.batch([db.prepare("DELETE FROM daily_stats"), db.prepare("DELETE FROM daily_feature_stats")]);
});
after(() => mf.dispose());

function post(body, contentType = "application/json") {
  return mf.dispatchFetch(origin + "/v1/pulse", {
    method: "POST", headers: { "Content-Type": contentType }, body,
  });
}

function stats(query = "", authorization = "Bearer " + token) {
  return mf.dispatchFetch(origin + "/v1/stats" + query, {
    headers: { Authorization: authorization },
  });
}

function day(offset = 0) {
  return new Intl.DateTimeFormat("sv-SE", { timeZone: "Asia/Shanghai" })
    .format(Date.now() + offset * 86_400_000);
}

async function assertEmpty() {
  for (const table of ["daily_stats", "daily_feature_stats"]) {
    assert.equal(await db.prepare("SELECT COUNT(*) FROM " + table).first("COUNT(*)"), 0);
  }
}

test("health, not found and method restrictions", async () => {
  const health = await mf.dispatchFetch(origin + "/health");
  assert.equal(health.status, 200);
  assert.deepEqual(await health.json(), { ok: true });
  assert.equal((await mf.dispatchFetch(origin + "/unknown")).status, 404);
  for (const [path, method, allow] of [
    ["/v1/pulse", "GET", "POST"], ["/v1/stats", "POST", "GET"], ["/health", "PUT", "GET"],
  ]) {
    const response = await mf.dispatchFetch(origin + path, { method });
    assert.equal(response.status, 405);
    assert.equal(response.headers.get("Allow"), allow);
  }
});

test("Beijing midnight moves writes, query windows, weeks and months together", async () => {
  // Sunday to Monday, and December to January, while UTC is still Sunday.
  const midnight = Date.parse("2024-01-01T00:00:00+08:00");
  const sample = { ...pulse, flags: ["groups"], period: { d: 1, w: 1, m: 1, n: 0 } };
  await recordPulse(db, sample, midnight - 1);
  await recordPulse(db, { ...sample, v: "2.0.0", flags: ["workbench"] }, midnight);
  const yesterday = await readStats(db, 1, false, midnight - 1);
  assert.equal(yesterday.to, "2023-12-31");
  assert.deepEqual(yesterday.features, [{ feature: "groups", count: 1, adoption_rate: 1 }]);
  const today = await readStats(db, 1, true, midnight);
  assert.equal(today.from, "2024-01-01");
  assert.equal(today.to, today.from);
  assert.equal(today.since, "2023-11-01");
  assert.deepEqual(today.versions, [{ version: "2.0.0", count: 1, share: 1 }]);
  assert.deepEqual(today.features, [{ feature: "workbench", count: 1, adoption_rate: 1 }]);
  assert.deepEqual(today.prior, yesterday.trend);
  const { series } = calendar(today);
  for (const key of ["dau", "wau", "mau"]) assert.equal(series[key].current, 1);
  const week = await readStats(db, 7, false, midnight + 8 * 3_600_000);
  assert.equal(week.from, "2023-12-26");
  assert.equal(week.to, today.to);
  assert.deepEqual(week.trend.map(row => row.day), [yesterday.to, today.to]);
});

test("UPSERT increments just one Beijing row per dimension set and one per unique flag", async () => {
  for (const period of [pulse.period, { d: 1, w: 0, m: 1, n: 1 }]) {
    const res = await post(JSON.stringify({ ...pulse, period }), "Application/JSON; charset=utf-8");
    assert.equal(res.status, 204);
    assert.equal(await res.text(), "");
  }
  assert.deepEqual((await db.prepare("SELECT * FROM daily_stats").all()).results, [{
    day: day(), version: "0.13.7", os: "win11", renderer: "software", dist: "installer",
    dau: 2, wau: 1, mau: 1, new_users: 1,
  }]);
  assert.deepEqual((await db.prepare("SELECT * FROM daily_feature_stats ORDER BY feature").all()).results, [
    { day: day(), feature: "everything", count: 2 },
    { day: day(), feature: "groups", count: 2 },
  ]);
});

test("rejects malformed JSON, unsupported fields, invalid values and media types before writing", async () => {
  const invalid = [
    "{", "null", "[]", "", "false",
    ...[
      { v: "bad-version" }, { os: "win12" }, { renderer: "gpu" }, { dist: "store" },
      { flags: ["groups", "unknown"] }, { flags: Array(11).fill("groups") },
      { period: { d: 0, w: 0, m: 0, n: 0 } }, { period: { ...pulse.period, id: 1 } },
      { device_id: "unexpected" }, { day: "2000-01-01" },
    ].map((fields) => JSON.stringify({ ...pulse, ...fields })),
  ];
  for (const body of invalid) {
    const res = await post(body);
    assert.equal(res.status, 400);
    assert.deepEqual(await res.json(), { error: "invalid_pulse" });
  }
  for (const media of ["", "text/plain", "application/jsonp", "text/plain; foo=application/json"]) {
    assert.equal((await post(JSON.stringify(pulse), media)).status, 400);
  }
  await assertEmpty();
});

test("enforces the inclusive 1024-byte limit before decoding JSON", async () => {
  const json = JSON.stringify(pulse);
  assert.equal((await post(json.padEnd(1025))).status, 413);
  assert.equal((await post(json.padEnd(1025), "text/plain")).status, 413);
  assert.equal((await post("界".repeat(342))).status, 413);
  await assertEmpty();
  assert.equal((await post(json.padEnd(1024))).status, 204);
});

test("a failed feature UPSERT rolls back the main row and every earlier feature", async (t) => {
  await db.prepare(`CREATE TRIGGER fail_feature BEFORE INSERT ON daily_feature_stats
    WHEN NEW.feature = 'everything' BEGIN SELECT RAISE(ABORT, 'test failure'); END`).run();
  t.after(() => db.prepare("DROP TRIGGER fail_feature").run());
  const res = await post(JSON.stringify(pulse));
  assert.equal(res.status, 500);
  assert.deepEqual(await res.json(), { error: "internal_error" });
  await assertEmpty();
});

test("stats requires a configured secret and the exact bearer token before validating days", async (t) => {
  const unconfigured = runtime();
  t.after(() => unconfigured.dispose());
  assert.equal((await unconfigured.dispatchFetch(origin + "/v1/stats", {
    headers: { Authorization: "Bearer " + token },
  })).status, 401);
  assert.equal((await mf.dispatchFetch(origin + "/v1/stats")).status, 401);
  for (const value of [token, "Basic " + token, "Bearer bad", "Bearer " + token.slice(1) + "x"]) {
    const res = await stats("?days=0", value);
    assert.equal(res.status, 401);
    assert.deepEqual(await res.json(), { error: "unauthorized" });
  }
  assert.equal((await stats("?days=366")).status, 400);
  assert.equal((await stats("?days=1&days=2")).status, 400);
  const res = await stats();
  assert.equal(res.status, 200);
  assert.equal(res.headers.get("Cache-Control"), "no-store");
  assert.deepEqual(await res.json(), {
    days: 30, from: day(-29), to: day(), trend: [], versions: [], os: [],
    renderers: [], distributions: [], features: [],
  });
});

test("stats aggregates days and dimensions, includes both bounds and excludes outside rows", async () => {
  assert.equal((await post(JSON.stringify(pulse))).status, 204);
  assert.equal((await post(JSON.stringify({
    ...pulse, flags: undefined, period: { d: 0, w: 0, m: 1, n: 1 },
  }))).status, 204);

  for (const offset of [-2, -1, 1]) {
    await db.batch([
      db.prepare(`INSERT INTO daily_stats VALUES (?, '1.0.0', 'win10', 'femtovg', 'scoop', 3, 2, 1, 1)`).bind(day(offset)),
      db.prepare("INSERT INTO daily_feature_stats VALUES (?, 'groups', 2)").bind(day(offset)),
    ]);
  }
  const res = await stats("?days=2");
  assert.equal(res.status, 200);
  assert.deepEqual(await res.json(), {
    days: 2, from: day(-1), to: day(),
    trend: [
      { day: day(-1), dau: 3, wau: 2, mau: 1, new_users: 1 },
      { day: day(), dau: 1, wau: 1, mau: 1, new_users: 1 },
    ],
    versions: [{ version: "1.0.0", count: 3, share: 0.75 }, { version: pulse.v, count: 1, share: 0.25 }],
    os: [{ os: "win10", count: 3, share: 0.75 }, { os: pulse.os, count: 1, share: 0.25 }],
    renderers: [{ renderer: "femtovg", count: 3, share: 0.75 }, { renderer: pulse.renderer, count: 1, share: 0.25 }],
    distributions: [{ dist: "scoop", count: 3, share: 0.75 }, { dist: pulse.dist, count: 1, share: 0.25 }],
    features: [
      { feature: "groups", count: 3, adoption_rate: 0.75 },
      { feature: "everything", count: 1, adoption_rate: 0.25 },
    ],
  });
  const today = await (await stats("?days=1")).json();
  assert.equal(today.trend.length, 1);
  assert.deepEqual(today.versions, [{ version: pulse.v, count: 1, share: 1 }]);
});

test("dashboard context requires the same token and cannot change range totals or exceed a year", async () => {
  const query = "?calendar=1&days=7";
  assert.equal((await stats(query, "Bearer wrong")).status, 401);
  assert.equal((await stats("?calendar=1&days=366")).status, 400);
  for (const offset of [-365, -364, -62, -61, -7, -6, 0, 1]) {
    await db.batch([
      db.prepare(`INSERT INTO daily_stats VALUES (?, '1.0.0', 'win10', 'femtovg', 'scoop', 3, 2, 1, 1)`).bind(day(offset)),
      db.prepare("INSERT INTO daily_feature_stats VALUES (?, 'groups', 2)").bind(day(offset)),
    ]);
  }
  const plain = await (await stats("?days=7")).json();
  const { since, prior, ...selected } = await (await stats(query)).json();
  assert.deepEqual(selected, plain);
  assert.deepEqual(selected.features, [{ feature: "groups", count: 4, adoption_rate: 2 / 3 }]);
  assert.equal(since, day(-61));
  assert.deepEqual(prior.map(item => item.day), [day(-61), day(-7)]);
  const year = await (await stats("?days=365&calendar=1")).json();
  assert.equal(year.since, year.from);
  assert.deepEqual(year.prior, []);
  assert.equal(year.trend[0].day, day(-364));
});

test("non-daily reports still count flags without producing an impossible adoption rate", async () => {
  const weekly = { ...pulse, flags: ["workbench"], period: { d: 0, w: 1, m: 0, n: 0 } };
  assert.equal((await post(JSON.stringify(weekly))).status, 204);
  const summary = await (await stats("?days=1")).json();
  assert.deepEqual(summary.versions, []);
  assert.deepEqual(summary.features, [{ feature: "workbench", count: 1, adoption_rate: null }]);
  assert.equal((await post(JSON.stringify({ ...weekly, period: pulse.period }))).status, 204);
  const updated = await (await stats("?days=1")).json();
  assert.deepEqual(updated.features, [{ feature: "workbench", count: 2, adoption_rate: null }]);
});
