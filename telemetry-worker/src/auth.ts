const encoder = new TextEncoder();

export async function authorized(request: Request, secret?: string): Promise<boolean> {
  const header = request.headers.get("Authorization");
  if (!secret || !header?.startsWith("Bearer ")) return false;

  // Compare fixed-length digests even when the candidate and secret lengths differ.
  const [actual, expected] = await Promise.all([
    crypto.subtle.digest("SHA-256", encoder.encode(header.slice(7))),
    crypto.subtle.digest("SHA-256", encoder.encode(secret)),
  ]);
  return crypto.subtle.timingSafeEqual(actual, expected);
}
