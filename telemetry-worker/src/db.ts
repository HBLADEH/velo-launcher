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

// Modern Beijing time is UTC+08:00. Shift instants once, never stored day labels.
function beijingDay(instant: number, daysAgo = 0): string {
  return new Date(instant + 8 * 3_600_000 - daysAgo * 86_400_000).toISOString().slice(0, 10);
}

export async function recordPulse(db: D1Database, pulse: Pulse, receivedAt: number): Promise<void> {
  const day = beijingDay(receivedAt);
  const { v, os, renderer, dist, flags, period: { d, w, m, n } } = pulse;
  await db.batch([
    db.prepare(UPSERT_STATS).bind(day, v, os, renderer, dist, d, w, m, n),
    ...flags.map((flag) => db.prepare(UPSERT_FEATURE).bind(day, flag)),
  ]);
}

export async function readStats(db: D1Database, days: number, calendar = false, now = Date.now()) {
  const to = beijingDay(now);
  const from = beijingDay(now, days - 1);
  // Include the start of the first calendar bucket and the prior month for
  // comparisons. Never extend a query beyond the API's 365-day horizon.
  const lookback = calendar ? Math.min(365, Math.max(62, days + 30)) : days;
  const since = beijingDay(now, lookback - 1);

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
      GROUP BY day ORDER BY day`).bind(since, to),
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
  const timeline = daily as { day: string; dau: number; wau: number; mau: number; new_users: number }[];
  const trend = timeline.filter((row) => row.day >= from);
  const featureCounts = counts as { feature: string; count: number }[];
  const activeDays = trend.reduce((sum, row) => sum + row.dau, 0);
  // Adoption is meaningful when clients include flags once per active day.
  const features = featureCounts.map(({ feature, count }) => ({
    feature,
    count,
    adoption_rate: activeDays > 0 && count <= activeDays ? count / activeDays : null,
  }));
  const stats = { days, from, to, trend, versions, os, renderers, distributions, features };
  return calendar
    ? { ...stats, since, prior: timeline.filter((row) => row.day < from) }
    : stats;
}
