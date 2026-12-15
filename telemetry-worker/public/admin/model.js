// The API supplies Beijing calendar dates. Do date-only arithmetic without
// converting those labels to the browser's local time zone.
const DAY = 86400000;
const iso = (time) => new Date(time).toISOString().slice(0, 10);
const shift = (date, days) => iso(Date.parse(date) + days * DAY);

const clock = new Intl.DateTimeFormat("zh-CN", {
  timeZone: "Asia/Shanghai", hourCycle: "h23",
  hour: "2-digit", minute: "2-digit", second: "2-digit",
});
export const beijingTime = instant => clock.format(instant);

function weekStart(isoDay) {
  return shift(isoDay, -((new Date(isoDay).getUTCDay() + 6) % 7));
}

function monthStart(isoDay) {
  return isoDay.slice(0, 8) + "01";
}

export const metrics = [
  { key: "dau", name: "今日活跃", unit: "DAU", title: "日活跃趋势", compare: "昨日" },
  { key: "wau", name: "本周活跃", unit: "WAU", title: "周活跃趋势", compare: "上周同期" },
  { key: "mau", name: "本月活跃", unit: "MAU", title: "月活跃趋势", compare: "上月同期" },
  { key: "new_users", name: "今日新增", unit: "", title: "每日新增趋势", compare: "昨日" },
];

// A reporting gap contributes zero pulses. Keep the distinction for the empty state.
export function calendar(stats) {
  const rows = new Map([...stats.prior, ...stats.trend].map(row => [row.day, row]));
  const timeline = [];
  for (let day = stats.since; day <= stats.to; day = shift(day, 1)) {
    timeline.push(rows.get(day) ?? { day, dau: 0, wau: 0, mau: 0, new_users: 0 });
  }
  const daily = timeline.slice(-stats.days);

  function aggregate(key) {
    const start = key === "wau" ? weekStart : key === "mau" ? monthStart : day => day;
    const periods = [];
    for (const row of timeline) {
      const from = start(row.day);
      // At 365 days we may not know the beginning of the oldest week/month.
      if (from < stats.since) continue;
      if (periods.at(-1)?.from !== from) periods.push({ from, value: 0 });
      const point = periods.at(-1);
      point.to = row.day;
      point.value += row[key];
    }
    const current = periods.at(-1);
    const previous = periods.at(-2);
    const elapsed = (Date.parse(current.to) - Date.parse(current.from)) / DAY;
    const end = shift(previous.from, elapsed);
    const comparison = timeline.reduce((sum, row) =>
      row.day >= previous.from && row.day <= previous.to && row.day <= end ? sum + row[key] : sum, 0);
    return {
      current: current.value, comparison,
      points: periods.filter(period => period.to >= stats.from),
    };
  }
  return {
    daily, series: Object.fromEntries(metrics.map(({ key }) => [key, aggregate(key)])),
    total: daily.reduce((sum, row) => sum + row.dau, 0),
  };
}

export function csv(daily) {
  return "\uFEFF日期 (北京时间),日活跃,周首次,月首次,新增\r\n" +
    daily.map(row => [row.day, row.dau, row.wau, row.mau, row.new_users].join(",")).join("\r\n");
}
