import type { Pulse } from "./validation";

const UPSERT_STATS = `
  INSERT INTO daily_stats (day, version, os, renderer, dist, dau, wau, mau, new_users)
  VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
  ON CONFLICT (day, version, os, renderer, dist) DO UPDATE SET
    dau = dau + excluded.dau,
    wau = wau + excluded.wau,
    mau = mau + excluded.mau,
    new_users = new_users + excluded.new_users`;

const UPSERT_FEATURE = `
  INSERT INTO daily_feature_stats (day, feature, count) VALUES (?, ?, 1)
  ON CONFLICT (day, feature) DO UPDATE SET count = count + 1`;

function utcDay(date: Date): string {
  return date.toISOString().slice(0, 10);
}

export async function recordPulse(db: D1Database, pulse: Pulse): Promise<void> {
  const day = utcDay(new Date());
  const { v, os, renderer, dist, flags, period: { d, w, m, n } } = pulse;
  await db.batch([
    db.prepare(UPSERT_STATS).bind(day, v, os, renderer, dist, d, w, m, n),
    ...flags.map((flag) => db.prepare(UPSERT_FEATURE).bind(day, flag)),
  ]);
}

export async function readStats(db: D1Database, days: number) {
  const today = new Date();
  const to = utcDay(today);
  const from = utcDay(new Date(today.getTime() - (days - 1) * 86_400_000));

  // Only the four literal column names below enter SQL. Bind both date bounds.
  const distribution = (column: "version" | "os" | "renderer" | "dist") =>
    db.prepare(`
      SELECT ${column}, SUM(dau) AS count,
             1.0 * SUM(dau) / SUM(SUM(dau)) OVER () AS share
      FROM daily_stats WHERE day BETWEEN ? AND ?
      GROUP BY ${column} HAVING SUM(dau) > 0
      ORDER BY count DESC, ${column}`).bind(from, to);

  const results = await db.batch([
    db.prepare(`
      SELECT day, SUM(dau) AS dau, SUM(wau) AS wau,
             SUM(mau) AS mau, SUM(new_users) AS new_users
      FROM daily_stats WHERE day BETWEEN ? AND ?
      GROUP BY day ORDER BY day`).bind(from, to),
    distribution("version"),
    distribution("os"),
    distribution("renderer"),
    distribution("dist"),
    db.prepare(`
      SELECT feature, SUM(count) AS count
      FROM daily_feature_stats WHERE day BETWEEN ? AND ?
      GROUP BY feature ORDER BY count DESC, feature`).bind(from, to),
  ]);

  const [daily, versions, os, renderers, distributions, counts] = results.map((r) => r.results);
  const trend = daily as { day: string; dau: number; wau: number; mau: number; new_users: number }[];
  const featureCounts = counts as { feature: string; count: number }[];
  const activeDays = trend.reduce((sum, row) => sum + row.dau, 0);
  // Adoption is meaningful when clients include flags once per active day.
  const features = featureCounts.map(({ feature, count }) => ({
    feature,
    count,
    adoption_rate: activeDays > 0 && count <= activeDays ? count / activeDays : null,
  }));
  return { days, from, to, trend, versions, os, renderers, distributions, features };
}
