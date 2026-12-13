import { calendar, metrics, csv } from "./model.js";
import { makePlot, number, svg } from "./chart.js";

const $ = selector => document.querySelector(selector);
const access = document.documentElement.dataset.auth === "access";
function el(tag, text, className) {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  if (className) node.className = className;
  return node;
}
const percent = n => n === null ? "—" : n > 0 && n < .001 ? "< 0.1%" : (100 * n).toFixed(1) + "%";
const pageSize = 14;
const plot = makePlot($("#plot"), day => {
  const offset = model.daily.findIndex(row => row.day === day);
  if (offset < 0) return;
  page = Math.floor((model.daily.length - 1 - offset) / pageSize);
  showDaily(day);
  view("daily");
  const row = $("tr.selected");
  row.focus({ preventScroll: true });
  row.scrollIntoView({ block: "center" });
});
let secret = "";
let pending;
let stats, model;
let active = metrics[0], dimension = "versions", page = 0;

function choose(selector, attribute, value) {
  const group = $(selector);
  [...group.children].forEach((button, i) => {
    const selected = button.dataset[attribute] === String(value);
    button.setAttribute("aria-pressed", selected);
    if (selected) group.style.setProperty("--selected-index", i);
  });
}

for (const metric of metrics) {
  const button = el("button");
  button.dataset.key = metric.key;
  const label = el("span", metric.name);
  label.append(el("small", metric.unit));
  button.append(label, el("strong"), el("span", "", "compare"));
  button.addEventListener("click", () => {
    active = metric;
    showTrend();
  });
  $("#metrics").append(button);
}

function showTrend() {
  choose("#metrics", "key", active.key);
  const { points } = model.series[active.key];
  const bars = active.key === "wau" || active.key === "mau";
  const hasData = stats.trend.length > 0 || (bars && points.some(p => p.value));
  $("#chart-title").textContent = active.title;
  const values = points.map(p => p.value);
  const total = values.reduce((a, b) => a + b, 0);
  let summary = "日均 " + number(Math.round(total / values.length * 10) / 10);
  if (bars) summary = active.key === "wau" ? "周一开周 · 本周累计中" : "自然月 · 本月累计中";
  if (active.key === "new_users") summary = "累计新增 " + number(total);
  $("#summary").textContent = hasData ? summary + (bars ? "" : "　峰值 " + number(Math.max(...values))) : "";
  plot({ points, metric: active, hasData });
}

const groups = {
  versions: ["version", {}],
  os: ["os", { win10: "Windows 10", win11: "Windows 11" }],
  renderers: ["renderer", { software: "Software", femtovg: "FemtoVG" }],
  distributions: ["dist", { installer: "安装版", portable: "便携版", scoop: "Scoop" }],
};
function showBreakdown() {
  choose("#dimension", "dim", dimension);
  const [key, labels] = groups[dimension];
  const items = stats[dimension];
  const target = $("#breakdown");
  if (!items.length) {
    target.replaceChildren(el("p", "暂无日活数据", "blank"));
    return;
  }
  const ring = el("div", undefined, "ring");
  const graphic = svg("svg", { viewBox: "0 0 120 120", "aria-hidden": true });
  const list = el("div", undefined, "legend");
  let offset = 0;
  // All versions remain readable in the list, the long tail shares one colour.
  for (const [i, entry] of items.entries()) {
    const value = entry[key];
    const color = "var(--slice" + Math.min(i, 5) + ")";
    const length = 100 * entry.share;
    if (i <= 5) {
      const arc = i === 5 ? 100 - offset : length;
      const gap = items.length === 1 ? 0 : Math.min(.5, arc / 4);
      graphic.append(svg("circle", {
        cx: 60, cy: 60, r: 52, pathLength: 100, fill: "none", stroke: color, "stroke-width": 12,
        "stroke-dasharray": (arc - gap) + " 100", "stroke-dashoffset": -offset,
      }));
    }
    offset += length;
    const row = el("div");
    const dot = el("i");
    dot.style.backgroundColor = color;
    const label = dimension === "versions" ? "v" + value : labels[value] ?? "其他";
    row.append(dot, el("span", label), el("span", number(entry.count)), el("b", percent(entry.share)));
    list.append(row);
  }
  const count = el("strong", number(model.total));
  if (count.textContent.length > 7) count.className = "compact";
  ring.append(graphic, count, el("span", "活跃人天"));
  target.replaceChildren(ring, list);
}

const names = { everything: "Everything", groups: "启动组合", workbench: "工作台" };
function showFeatures() {
  const target = $("#features");
  target.replaceChildren();
  if (!model.total && !stats.features.length) {
    target.append(el("p", "暂无功能数据", "blank"));
    return;
  }
  const rows = [...stats.features];
  for (const feature in names) {
    if (!rows.some(row => row.feature === feature))
      rows.push({ feature, count: 0, adoption_rate: model.total ? 0 : null });
  }
  for (const { feature, count, adoption_rate: rate } of rows) {
    const row = el("div");
    const bar = el("div", undefined, "bar");
    const fill = el("i");
    fill.style.width = (rate ?? 0) * 100 + "%";
    bar.append(fill);
    row.append(el("span", names[feature]), el("span", number(count) + " 次"), el("b", percent(rate)), bar);
    target.append(row);
  }
}

function showDaily(selectedDay) {
  const daily = model.daily;
  const rows = daily.slice().reverse().slice(page * pageSize, (page + 1) * pageSize);
  const pages = Math.ceil(daily.length / pageSize);
  $("tbody").replaceChildren(...rows.map(row => {
    const tr = el("tr");
    if (row.day === selectedDay) {
      tr.className = "selected";
      tr.tabIndex = -1;
    }
    tr.append(el("td", row.day), ...[row.dau, row.wau, row.mau, row.new_users].map(n => el("td", number(n))));
    return tr;
  }));
  $("#pages span").textContent = "共 " + daily.length + " 天　" + (page + 1) + " / " + pages;
  $("#prev").disabled = page === 0;
  $("#next").disabled = page === pages - 1;
}

function render() {
  $("#dates").textContent = stats.from.replaceAll("-", ".") + " – " + stats.to.replaceAll("-", ".") + " UTC";
  choose("#range", "days", stats.days);
  for (const metric of metrics) {
    const { current, comparison } = model.series[metric.key];
    const button = $('#metrics [data-key="' + metric.key + '"]');
    button.querySelector("strong").textContent = number(current);
    button.querySelector(".compare").textContent = metric.compare + "  " + number(comparison);
  }
  showTrend();
  showBreakdown();
  showFeatures();
  showDaily();
}

function view(name) {
  choose("nav", "view", name);
  $("#daily").hidden = name !== "daily";
  $("#overview").hidden = name !== "overview";
  $("#page-title").textContent = name === "daily" ? "每日明细" : "活跃概览";
}

function reveal(on) {
  $("#token").type = on ? "text" : "password";
  $("#reveal").setAttribute("aria-label", on ? "隐藏密钥" : "显示密钥");
  $("#reveal use").setAttribute("href", on ? "#eye-off" : "#eye");
}

function loginMessage(message) {
  $("#login-error").textContent = message;
  $("#login-error").hidden = !message;
}
function busy(on) {
  $("#enter").disabled = on;
  $("#enter span").textContent = on ? "正在查询…" : access ? "重新验证" : "查看统计";
  $("#refresh").disabled = on;
  $("#dashboard").setAttribute("aria-busy", on);
  for (const button of document.querySelectorAll("#range button")) button.disabled = on;
}

function logout(message = "") {
  pending?.abort();
  pending = undefined;
  secret = "";
  stats = model = null;
  page = 0;
  active = metrics[0];
  dimension = "versions";
  $("dialog").close();
  $("#dashboard").hidden = true;
  $("#retry").onclick = null;
  $("#gate").hidden = false;
  $("#token").value = "";
  reveal(false);
  view("overview");
  plot(null);
  for (const node of document.querySelectorAll("#metrics strong, .compare, #summary, #dates, #updated, #tip, #breakdown, #features, tbody, #pages span"))
    node.replaceChildren();
  busy(false);
  loginMessage(message);
  if (!access) $("#token").focus();
}

async function load(days, token = secret) {
  if (pending) return;
  const request = pending = new AbortController();
  const timer = setTimeout(() => request.abort(), 12000);
  const entering = !stats;
  loginMessage("");
  $("#notice").hidden = true;
  $("#retry").onclick = null;
  busy(true);
  try {
    const response = await fetch("/v1/stats?calendar=1&days=" + days, {
      headers: access ? {} : { Authorization: "Bearer " + token },
      credentials: access ? "same-origin" : "omit", cache: "no-store",
      redirect: "manual", signal: request.signal,
    });
    if (request !== pending) return;
    if (access && (response.type === "opaqueredirect" || [401, 403].includes(response.status) ||
      (response.ok && !response.headers.get("Content-Type")?.includes("application/json")))) {
      $("#access-status").textContent = "请使用已授权的邮箱重新登录。";
      return logout("登录已过期或没有查看权限。");
    }
    if (response.status === 401) {
      if (!entering) return logout("查询密钥已失效，请重新登录。");
      loginMessage("查询密钥无效，请检查后重试。");
      $("#token").focus();
      $("#token").select();
      return;
    }
    if (!response.ok) throw new Error();
    const data = await response.json();
    if (request !== pending) return;
    const next = calendar(data);
    if (days !== stats?.days) page = 0;
    stats = data;
    model = next;
    secret = token;
    $("#token").value = "";
    $("#gate").hidden = true;
    $("#dashboard").hidden = false;
    render();
    $("#updated").textContent = new Date().toISOString().slice(11, 19) + " UTC 更新";
    if (entering) $("#page-title").focus();
  } catch {
    if (request !== pending) return;
    if (entering) {
      if (access) $("#access-status").textContent = "Cloudflare Access";
      loginMessage("暂时无法读取统计，请检查网络后重试。");
    }
    else {
      $("#notice span").textContent = "近 " + days + " 天的数据更新失败，仍显示上次结果。";
      $("#notice").hidden = false;
      $("#retry").onclick = () => load(days);
    }
  } finally {
    clearTimeout(timer);
    if (pending === request) {
      pending = undefined;
      busy(false);
    }
  }
}

$("#login").onsubmit = event => {
  event.preventDefault();
  if (access) return location.replace("/admin");
  reveal(false);
  const token = $("#token").value.trim();
  if (!token || /[^\x20-\x7e]/.test(token)) return loginMessage("请输入有效的查询密钥。");
  load(30, token);
};
$("#reveal").onclick = () => reveal($("#token").type === "password");
$("#token").oninput = () => loginMessage("");
$("#logout").onclick = () => {
  logout();
  if (access) location.replace("/cdn-cgi/access/logout");
};
addEventListener("pagehide", () => logout());
addEventListener("pageshow", event => {
  if (access && event.persisted) location.replace("/admin");
});
$("#refresh").onclick = () => load(stats.days);
$("#explain").onclick = () => $("dialog").showModal();
for (const button of document.querySelectorAll("nav button")) button.onclick = () => view(button.dataset.view);
for (const button of document.querySelectorAll("#range button"))
  button.onclick = () => load(Number(button.dataset.days));
for (const button of document.querySelectorAll("#dimension button")) {
  button.onclick = () => {
    dimension = button.dataset.dim;
    showBreakdown();
  };
}
$("#next").onclick = () => { page++; showDaily(); };
$("#prev").onclick = () => { page--; showDaily(); };
$("#export").onclick = () => {
  const link = el("a");
  link.download = "Velo-" + stats.from + "-" + stats.to + ".csv";
  link.href = URL.createObjectURL(new Blob([csv(model.daily)], { type: "text/csv;charset=utf-8" }));
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
};
function theme(dark) {
  document.documentElement.classList.toggle("dark", dark);
  for (const button of document.querySelectorAll(".theme")) {
    button.querySelector("use").setAttribute("href", dark ? "#sun" : "#moon");
    button.title = dark ? "切换到浅色" : "切换到深色";
    button.setAttribute("aria-label", button.title);
    button.onclick = () => theme(!dark);
  }
}
theme(matchMedia("(prefers-color-scheme: dark)").matches);
view("overview");
if (access) {
  $("#token").disabled = true;
  load(30);
}
