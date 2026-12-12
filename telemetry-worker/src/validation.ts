const VERSION = /^\d+\.\d+\.\d+([-.][0-9A-Za-z]+)?$/;
const OS = ["win10", "win11", "other"] as const;
const RENDERERS = ["software", "femtovg", "other"] as const;
const DISTRIBUTIONS = ["installer", "portable", "scoop", "other"] as const;
const FEATURES = ["everything", "groups", "workbench"] as const;
const FIELDS = new Set(["v", "os", "renderer", "dist", "flags", "period"]);
const MAX_BYTES = 1024;

type Bit = 0 | 1;

export interface Pulse {
  v: string;
  os: (typeof OS)[number];
  renderer: (typeof RENDERERS)[number];
  dist: (typeof DISTRIBUTIONS)[number];
  flags: (typeof FEATURES)[number][];
  period: { d: Bit; w: Bit; m: Bit; n: Bit };
}

function isObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function oneOf<T extends string>(choices: readonly T[], value: unknown): value is T {
  return choices.some((choice) => choice === value);
}

function isBit(value: unknown): value is Bit {
  return value === 0 || value === 1;
}

export function validatePulse(input: unknown): Pulse | null {
  if (!isObject(input) || Object.keys(input).some((key) => !FIELDS.has(key))) return null;

  const { v, os, renderer, dist, flags = [], period } = input;
  if (
    typeof v !== "string" || v.length > 24 || !VERSION.test(v) ||
    !oneOf(OS, os) || !oneOf(RENDERERS, renderer) || !oneOf(DISTRIBUTIONS, dist) ||
    !Array.isArray(flags) || flags.length > 10 ||
    !isObject(period) || Object.keys(period).length !== 4
  ) return null;

  const { d, w, m, n } = period;
  if (!isBit(d) || !isBit(w) || !isBit(m) || !isBit(n) || d + w + m + n === 0) {
    return null;
  }

  const unique = new Set<Pulse["flags"][number]>();
  for (const flag of flags) {
    if (!oneOf(FEATURES, flag)) return null;
    unique.add(flag);
  }
  return { v, os, renderer, dist, flags: [...unique], period: { d, w, m, n } };
}

// Bound actual bytes even for chunked requests. Never buffer an unbounded body.
export async function readPulse(request: Request): Promise<Pulse | 400 | 413> {
  if (!request.body) return 400;
  const reader = request.body.getReader();
  const buffer = new Uint8Array(MAX_BYTES);
  let size = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (size + value.byteLength > MAX_BYTES) {
        void reader.cancel().catch(() => {});
        return 413;
      }
      buffer.set(value, size);
      size += value.byteLength;
    }
    const contentType = request.headers.get("Content-Type")?.split(";", 1)[0];
    if (contentType?.trim().toLowerCase() !== "application/json") return 400;
    const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: false });
    const json = decoder.decode(buffer.subarray(0, size));
    return validatePulse(JSON.parse(json)) ?? 400;
  } catch {
    return 400;
  } finally {
    reader.releaseLock();
  }
}

export function parseDays(params: URLSearchParams): number | null {
  const values = params.getAll("days");
  if (values.length === 0) return 30;
  const [raw] = values;
  if (values.length !== 1 || !raw || !/^[1-9]\d{0,2}$/.test(raw)) return null;
  const days = Number(raw);
  return days <= 365 ? days : null;
}
