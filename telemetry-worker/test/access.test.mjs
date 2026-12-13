import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { readFile } from "node:fs/promises";
import { after, before, test } from "node:test";
import { build } from "esbuild";
import { exportJWK, generateKeyPair, SignJWT } from "jose";
import { Miniflare } from "miniflare";

const origin = "https://telemetry.test";
const issuer = "https://test-team.cloudflareaccess.com";
const email = "admin@example.org";
const audience = "a".repeat(64);
const secret = randomBytes(32).toString("hex");
const pair = await generateKeyPair("RS256");
const key = { ...await exportJWK(pair.publicKey), kid: "test-key", alg: "RS256" };
const config = {
  ACCESS_TEAM: "test-team",
  ACCESS_AUD: audience,
  ACCESS_EMAIL_SHA256: createHash("sha256").update(email).digest("hex"),
  STATS_API_TOKEN: secret,
};

// Use a temporary signing key and an in-memory JWKS. No live Access or D1 calls.
const { outputFiles } = await build({
  format: "esm", bundle: true, write: false,
  stdin: { resolveDir: process.cwd(), contents: `
    import worker from "./src/index.ts";
    globalThis.fetch = async url => {
      if (url.toString() !== "${issuer}/cdn-cgi/access/certs") throw new Error();
      return Response.json({ keys: [${JSON.stringify(key)}] });
    };
    const ASSETS = { fetch: async url => new Response(
      url.pathname === "/admin.html" ? "<html><body>Dashboard</body></html>" : "asset",
      { headers: { "Content-Type": "text/html", "Cache-Control": "no-store" } }
    ) };
    export default {
      fetch: (request, env) => worker.fetch(request, { ...env, ASSETS })
    };
  ` },
});

function runtime(bindings) {
  const env = { DB: { type: "d1", id: "DB" } };
  for (const [name, value] of Object.entries(bindings)) env[name] = { type: "text", value };
  return new Miniflare({
    workers: [{ config: {
      name: "velo-access-test", compatibilityDate: "2026-12-01", env,
      manifest: {
        mainModule: "worker.mjs",
        modules: { "worker.mjs": { type: "esm", contents: outputFiles[0].text } },
      },
    } }], cf: false, enableDevRegistry: false,
  });
}

const mf = runtime(config);
before(async () => {
  const db = await mf.getD1Database("DB");
  const schema = await readFile("migrations/0001_init.sql", "utf8");
  for (const sql of schema.split(";")) if (sql.trim()) await db.prepare(sql).run();
});
after(() => mf.dispose());

async function assertion(fields = {}, signingKey = pair.privateKey) {
  const now = Math.floor(Date.now() / 1000);
  const jwt = await new SignJWT({
    iss: issuer, aud: [audience], type: "app", sub: "test", iat: now, exp: now + 300,
    email: email.toUpperCase(), ...fields,
  }).setProtectedHeader({ alg: "RS256", kid: key.kid }).sign(signingKey);
  return { "Cf-Access-Jwt-Assertion": jwt };
}

test("Access authenticates the page, assets and private queries without the browser needing a secret", async () => {
  const headers = await assertion();
  for (const path of ["/admin", "/admin/"]) {
    const res = await mf.dispatchFetch(origin + path, { headers });
    assert.equal(res.status, 200);
    assert.match(await res.text(), /<html data-auth="access">/);
    assert.equal(res.headers.get("Cache-Control"), "no-store");
  }
  const asset = await mf.dispatchFetch(origin + "/admin/app.js", { headers });
  assert.equal(await asset.text(), "asset");
  const stats = await mf.dispatchFetch(origin + "/v1/stats?calendar=1&days=7", { headers });
  assert.equal(stats.status, 200);
  assert.equal((await stats.json()).days, 7);
  const api = value => mf.dispatchFetch(origin + "/v1/stats", {
    headers: { ...headers, Authorization: "Bearer " + value },
  });
  assert.equal((await api(secret)).status, 200);
  assert.equal((await api("invalid")).status, 401);
});

test("a token alone, an unsigned email, and cookies cannot bypass the Access gate", async () => {
  const headers = {
    Authorization: "Bearer " + secret,
    "Cf-Access-Authenticated-User-Email": email,
    Cookie: "CF_Authorization=invalid",
  };
  for (const path of ["/admin", "/admin/", "/admin/app.js", "/v1/stats?days=0"]) {
    assert.equal((await mf.dispatchFetch(origin + path, { headers })).status, 403);
  }
  assert.equal((await mf.dispatchFetch(origin + "/admin.html")).status, 404);
});

test("wrong key, issuer, audience, email, token type, expiration and missing claims are denied", async () => {
  const other = await generateKeyPair("RS256");
  for (const headers of [
    { "Cf-Access-Jwt-Assertion": "bad" }, await assertion({}, other.privateKey),
    await assertion({ iss: "https://other.cloudflareaccess.com" }),
    await assertion({ aud: ["b".repeat(64)] }), await assertion({ email: "else@example.org" }),
    await assertion({ type: "org" }), await assertion({ exp: 1 }),
    await assertion({ exp: undefined }), await assertion({ email: undefined }),
    await assertion({ nbf: Math.floor(Date.now() / 1000) + 300 }),
  ]) {
    const res = await mf.dispatchFetch(origin + "/v1/stats", { headers });
    assert.equal(res.status, 403);
    assert.deepEqual(await res.json(), { error: "access_denied" });
  }
});

test("partial configuration and unavailable keys deny the admin even with a valid API token", async t => {
  for (const bindings of [{ ACCESS_TEAM: "test-team" }, { ...config, ACCESS_TEAM: "unavailable" }]) {
    const instance = runtime({ ...bindings, STATS_API_TOKEN: secret });
    t.after(() => instance.dispose());
    const headers = { ...await assertion(), Authorization: "Bearer " + secret };
    assert.equal((await instance.dispatchFetch(origin + "/admin", { headers })).status, 403);
  }
});

test("health and the anonymous client remain independent of Access", async () => {
  assert.equal((await mf.dispatchFetch(origin + "/health")).status, 200);
  const res = await mf.dispatchFetch(origin + "/v1/pulse", {
    method: "POST", headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ v: "0.13.7", os: "win11", renderer: "software", dist: "portable",
      period: { d: 1, w: 0, m: 0, n: 0 } }),
  });
  assert.equal(res.status, 204);
});
