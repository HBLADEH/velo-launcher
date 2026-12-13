import { createRemoteJWKSet, jwtVerify } from "jose";

export interface AccessConfig {
  ACCESS_TEAM?: string;
  ACCESS_AUD?: string;
  ACCESS_EMAIL_SHA256?: string;
}

// Cache only the team's public keys. Never keep assertions or identity claims.
let keys: { issuer: string; resolve: ReturnType<typeof createRemoteJWKSet> } | undefined;

export function usesAccess(env: AccessConfig): boolean {
  return env.ACCESS_TEAM !== undefined || env.ACCESS_AUD !== undefined ||
    env.ACCESS_EMAIL_SHA256 !== undefined;
}

export async function accessAllowed(request: Request, env: AccessConfig): Promise<boolean> {
  const { ACCESS_TEAM: team, ACCESS_AUD: aud, ACCESS_EMAIL_SHA256: emailHash } = env;
  const assertion = request.headers.get("Cf-Access-Jwt-Assertion");
  if (!team || !/^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(team) ||
      !aud || !/^[a-f0-9]{64}$/i.test(aud) ||
      !emailHash || !/^[a-f0-9]{64}$/.test(emailHash) ||
      !assertion || assertion.length > 16384) return false;

  const issuer = `https://${team}.cloudflareaccess.com`;
  try {
    if (keys?.issuer !== issuer) {
      keys = {
        issuer,
        resolve: createRemoteJWKSet(new URL("/cdn-cgi/access/certs", issuer), { timeoutDuration: 4000 }),
      };
    }
    const { payload } = await jwtVerify(assertion, keys.resolve, {
      issuer, audience: aud, algorithms: ["RS256"],
      requiredClaims: ["exp", "iat", "sub", "type", "email"],
    });
    if (payload.type !== "app" || typeof payload.email !== "string" || !payload.email) return false;
    const email = new TextEncoder().encode(payload.email.trim().toLowerCase());
    const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", email));
    return Array.from(hash, byte => byte.toString(16).padStart(2, "0")).join("") === emailHash;
  } catch {
    // Fail closed on invalid signatures, unavailable keys and all claim errors.
    return false;
  }
}
