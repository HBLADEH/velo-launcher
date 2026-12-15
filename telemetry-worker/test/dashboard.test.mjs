import assert from "node:assert/strict";
import { test } from "node:test";
import { beijingTime, calendar, csv } from "../public/admin/model.js";

test("refresh clock shows Beijing time including midnight", () => {
  assert.equal(beijingTime(Date.parse("2026-12-14T15:59:59Z")), "23:59:59");
  assert.equal(beijingTime(Date.parse("2026-12-14T16:00:00Z")), "00:00:00");
});

function row(day, dau, wau = 0, mau = 0, new_users = 0) {
  return { day, dau, wau, mau, new_users };
}

function range(to, trend, days = 7) {
  const before = n => new Date(Date.parse(to) - n * 86400000).toISOString().slice(0, 10);
  const from = before(days - 1);
  return calendar({
    from, to, days, since: before(Math.min(365, Math.max(62, days + 30)) - 1),
    trend: trend.filter(item => item.day >= from),
    prior: trend.filter(item => item.day < from),
  });
}

test("sparse timeline fills missing days and keeps context out of daily totals and CSV", () => {
  const { daily, total, series } = range("2026-12-12", [
    row("2026-12-01", 8, 3, 8, 1), row("2026-12-07", 5, 5, 1),
    row("2026-12-11", 4, 1, 1), row("2026-12-12", 6, 2, 1, 1),
  ]);
  assert.equal(daily.length, 7);
  assert.deepEqual(daily[0], row("2026-12-06", 0));
  assert.equal(total, 15);
  assert.equal(series.dau.current, 6);
  assert.equal(series.dau.comparison, 4);
  assert.equal(series.new_users.current, 1);
  assert.equal(series.new_users.comparison, 0);
  assert.equal(series.wau.current, 8);
  assert.equal(series.mau.current, 11);
  assert.equal(series.mau.points.length, 1);
  const lines = csv(daily).split("\r\n");
  assert.equal(lines[0], "\uFEFF日期 (北京时间),日活跃,周首次,月首次,新增");
  assert.equal(lines.length, 8);
  assert.equal(lines.at(-1), "2026-12-12,6,2,1,1");
  assert.equal(lines[1], "2026-12-06,0,0,0,0");
});

test("week starts on Monday across year boundary and compares only elapsed weekdays", () => {
  const { series } = range("2027-01-01", [
    row("2026-12-21", 5, 5), row("2026-12-26", 4, 3), row("2026-12-28", 8, 8),
    row("2026-12-31", 6, 2), row("2027-01-01", 9, 3, 9),
  ]);
  assert.deepEqual(series.wau.points, [
    { from: "2026-12-21", to: "2026-12-27", value: 8 },
    { from: "2026-12-28", to: "2027-01-01", value: 13 },
  ]);
  assert.equal(series.wau.comparison, 5);
  assert.equal(series.mau.current, 9);
});

test("month comparison clamps to February 29 and never leaks into March", () => {
  const { series } = range("2024-03-31", [
    row("2024-02-01", 7, 3, 7), row("2024-02-29", 3, 2, 2),
    row("2024-03-01", 12, 4, 12), row("2024-03-31", 5, 1, 1),
  ]);
  assert.equal(series.mau.comparison, 9);
  assert.equal(series.mau.current, 13);
  assert.equal(series.dau.current, 5);
  assert.equal(series.dau.comparison, 0);
});

test("no data has zero totals, and the 365-day horizon skips a truncated first period", () => {
  const { daily, series, total } = range("2026-12-12", [], 365);
  assert.equal(total, 0);
  assert.equal(daily.length, 365);
  assert.equal(series.mau.points[0].from, "2026-01-01");
  assert.equal(series.wau.points[0].from, "2025-12-15");
  for (const metric of Object.values(series)) {
    assert.equal(metric.current, 0);
    assert.equal(metric.comparison, 0);
  }
});
