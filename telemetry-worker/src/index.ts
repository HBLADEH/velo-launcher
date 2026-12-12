import { authorized } from "./auth";
import { readStats, recordPulse } from "./db";
import { parseDays, readPulse } from "./validation";

interface Env {
  DB: D1Database;
  STATS_API_TOKEN?: string;
}

function error(status: number, code: string, headers?: Record<string, string>) {
  return Response.json({ error: code }, {
    status,
    headers: { "Cache-Control": "no-store", ...headers },
  });
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    const path = url.pathname;
    if (path !== "/v1/pulse" && path !== "/v1/stats" && path !== "/health") {
      return error(404, "not_found");
    }
    const method = path === "/v1/pulse" ? "POST" : "GET";
    if (request.method !== method) {
      return error(405, "method_not_allowed", { Allow: method });
    }
    if (path === "/health") return Response.json({ ok: true });

    try {
      if (path === "/v1/pulse") {
        const pulse = await readPulse(request);
        if (pulse === 413) return error(413, "body_too_large");
        if (pulse === 400 || url.search) return error(400, "invalid_pulse");
        await recordPulse(env.DB, pulse);
        return new Response(null, { status: 204 });
      }

      if (!await authorized(request, env.STATS_API_TOKEN)) {
        return error(401, "unauthorized", { "WWW-Authenticate": "Bearer" });
      }
      const days = parseDays(url.searchParams);
      if (days === null) return error(400, "invalid_days");
      return Response.json(await readStats(env.DB, days), {
        headers: { "Cache-Control": "no-store" },
      });
    } catch {
      return error(500, "internal_error");
    }
  },
} satisfies ExportedHandler<Env>;
