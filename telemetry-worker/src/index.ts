import { accessAllowed, usesAccess, type AccessConfig } from "./access";
import { authorized } from "./auth";
import { readStats, recordPulse } from "./db";
import { parseDays, readPulse } from "./validation";

interface Env extends AccessConfig {
  DB: D1Database;
  ASSETS: Fetcher;
  STATS_API_TOKEN?: string;
}

function error(status: number, code: string, headers?: Record<string, string>) {
  return Response.json({ error: code }, {
    status,
    headers: { "Cache-Control": "no-store", ...headers },
  });
}

async function dashboard(url: URL, env: Env, access: boolean) {
  const index = url.pathname === "/admin" || url.pathname === "/admin/";
  const assetUrl = new URL(url.origin);
  assetUrl.pathname = index ? "/admin.html" : url.pathname;
  const response = await env.ASSETS.fetch(assetUrl);
  if (!index || !access || !response.ok) return response;
  return new HTMLRewriter().on("html", {
    element(element) { element.setAttribute("data-auth", "access"); },
  }).transform(response);
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    const path = url.pathname;
    const admin = path === "/admin" || path.startsWith("/admin/");
    if (!admin && path !== "/v1/pulse" && path !== "/v1/stats" && path !== "/health") {
      return error(404, "not_found");
    }
    const method = path === "/v1/pulse" ? "POST" : "GET";
    if (request.method !== method && !(admin && request.method === "HEAD")) {
      return error(405, "method_not_allowed", { Allow: admin ? "GET, HEAD" : method });
    }
    if (path === "/health") return Response.json({ ok: true });

    try {
      if (path === "/v1/pulse") {
        const receivedAt = Date.now();
        const pulse = await readPulse(request);
        if (pulse === 413) return error(413, "body_too_large");
        if (pulse === 400 || url.search) return error(400, "invalid_pulse");
        await recordPulse(env.DB, pulse, receivedAt);
        return new Response(null, { status: 204 });
      }

      const access = usesAccess(env);
      if (access && !await accessAllowed(request, env)) {
        return error(403, "access_denied");
      }
      if (admin) return await dashboard(url, env, access);

      // Access sessions authorize the UI. An explicit API token must also
      // be valid, and can never substitute for Access once it is enabled.
      if ((!access || request.headers.has("Authorization")) &&
          !await authorized(request, env.STATS_API_TOKEN)) {
        return error(401, "unauthorized", { "WWW-Authenticate": "Bearer" });
      }
      const days = parseDays(url.searchParams);
      if (days === null) return error(400, "invalid_days");
      return Response.json(await readStats(env.DB, days, url.searchParams.get("calendar") === "1"), {
        headers: { "Cache-Control": "no-store" },
      });
    } catch {
      return error(500, "internal_error");
    }
  },
} satisfies ExportedHandler<Env>;
