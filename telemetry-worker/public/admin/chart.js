export const number = value => value.toLocaleString("zh-CN");
const short = day => day.slice(5).replace("-", "/");
const clamp = (v, min, max) => Math.max(min, Math.min(max, v));

export function svg(tag, attributes, label) {
  const element = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, value);
  if (label !== undefined) element.textContent = label;
  return element;
}

function tickStep(peak) {
  const raw = Math.max(1, peak / 4);
  const base = 10 ** Math.floor(Math.log10(raw));
  return Math.ceil([1, 2, 2.5, 5, 10].find(n => n * base >= raw) * base);
}

export function makePlot(container, openDay) {
  const canvas = container.querySelector("svg");
  const tip = container.querySelector("#tip");
  const empty = container.querySelector("#empty");
  let selection = null;
  let pinned = false;
  let index = -1;
  let hitTest, highlight;
  function hide() {
    pinned = false;
    tip.hidden = true;
    canvas.querySelector(".cursor")?.remove();
    index = -1;
  }

  function draw() {
    const restore = index;
    const wasPinned = pinned;
    hide();
    canvas.replaceChildren();
    if (!selection || !container.clientWidth) return;
    const { points, metric, hasData } = selection;
    const bars = metric.key === "wau" || metric.key === "mau";
    const width = container.clientWidth;
    const top = 13;
    const bottom = container.clientHeight - 32;
    const max = Math.max(...points.map(point => point.value));
    const step = tickStep(max);
    const ticks = Math.max(3, Math.ceil(max / step));
    const start = Math.max(26, number(ticks * step).length * 7 + 14);
    const end = width - (bars ? 4 : 20);
    const spacing = (end - start) / (bars ? points.length : points.length - 1);
    const x = i => start + (i + (bars ? .5 : 0)) * spacing;
    const y = value => bottom - (bottom - top) * value / (step * ticks);
    const gradient = svg("linearGradient", { id: "area", x1: 0, y1: 0, x2: 0, y2: 1 });
    for (const [offset, opacity] of [[0, .19], [1, .008]]) {
      gradient.append(svg("stop", { offset, "stop-color": "var(--line)", "stop-opacity": opacity }));
    }
    canvas.append(gradient);
    for (let i = 0; i <= ticks; i++) {
      const cy = y(i * step);
      canvas.append(svg("line", { x1: start, x2: end, y1: cy, y2: cy, stroke: "var(--border)",
        "stroke-dasharray": i ? "4 4" : "none" }));
      if (hasData) canvas.append(svg("text", { x: start - 12, y: cy + 4, "text-anchor": "end" }, number(i * step)));
    }
    const last = points.length - 1;
    const labels = Math.min(last, Math.max(1, Math.floor((end - start) / (metric.key === "mau" ? 80 : 76))));
    for (let i = 0; i <= labels; i++) {
      const j = labels ? Math.round(last * i / labels) : 0;
      const date = points[j].from;
      const label = metric.key === "mau" ? date.slice(0, 7).replace("-", "/") : short(date);
      canvas.append(svg("text", { x: clamp(x(j), 26, width - label.length * 3.7), y: bottom + 25, "text-anchor": "middle" }, label));
    }
    empty.hidden = hasData;
    container.tabIndex = hasData ? 0 : -1;
    if (!hasData) return;

    if (bars) {
      const barWidth = Math.min(58, spacing * .58);
      points.forEach(({ value }, i) => canvas.append(svg("rect", {
        x: x(i) - barWidth / 2, y: y(value), rx: Math.min(barWidth / 4, 4), width: barWidth,
        height: bottom - y(value), fill: "var(--line)", opacity: i === last ? 1 : .6,
      })));
    } else {
      const d = points.map(({ value }, i) => (i ? "L" : "M") + x(i) + " " + y(value)).join(" ");
      canvas.append(
        svg("path", { d: d + " V" + bottom + " H" + start + " Z", fill: "url(#area)" }),
        svg("path", { d, stroke: "var(--line)", "stroke-width": points.length > 90 ? 1.6 : 2.5,
          fill: "none", "stroke-linejoin": "round", "stroke-linecap": "round" }),
      );
      for (const [i, point] of points.entries()) {
        if (i !== last && spacing < 22) continue;
        canvas.append(svg("circle", { cx: x(i), cy: y(point.value), r: i === last ? 4.2 : 2.6,
          stroke: "var(--line)", "stroke-width": 2, fill: "var(--surface)" }));
      }
    }

    hitTest = offset => clamp(Math.round((offset - x(0)) / spacing), 0, last);
    highlight = (i, pin = false) => {
      hide();
      pinned = pin;
      index = clamp(i, 0, last);
      const point = points[index], cx = x(index), cy = y(point.value);
      const cursor = svg("g", { class: "cursor" });
      cursor.append(
        svg("line", { x1: cx, x2: cx, y1: top, y2: bottom, stroke: "var(--line)", "stroke-dasharray": "3 4" }),
        svg("circle", { cx, cy, r: 5, fill: "var(--line)", stroke: "var(--surface)", "stroke-width": 2 }),
      );
      canvas.append(cursor);
      const value = document.createElement("strong");
      value.textContent = metric.title.replace("趋势", "") + "  " + number(point.value);
      const range = bars ? point.from + " 至 " + point.to : point.from;
      tip.replaceChildren(range, value);
      if (pinned) {
        const link = document.createElement("button");
        link.textContent = bars ? "查看期末当天明细" : "查看当天明细";
        link.onclick = event => {
          event.stopPropagation();
          openDay(point.to);
        };
        tip.append(link);
      }
      tip.hidden = false;
      tip.style.left = clamp(cx + 14 + tip.offsetWidth > width ? cx - tip.offsetWidth - 14 : cx + 14,
        0, width - tip.offsetWidth) + "px";
      tip.style.top = clamp(cy - 44, 0, bottom - tip.offsetHeight) + "px";
    };
    if (restore >= 0) highlight(restore, wasPinned);
  }

  function point(event, pin) {
    if (!selection?.hasData || !hitTest || tip.contains(event.target)) return;
    const next = hitTest(event.clientX - container.getBoundingClientRect().left);
    if (pinned && next === index) hide();
    else highlight(next, pin);
  }
  container.addEventListener("click", event => point(event, true));
  container.addEventListener("pointermove", event => {
    if (!pinned && event.pointerType !== "touch") point(event, false);
  });
  container.addEventListener("pointerleave", () => { if (!pinned) hide(); });
  container.addEventListener("focusout", event => { if (!container.contains(event.relatedTarget)) hide(); });
  document.addEventListener("pointerdown", event => { if (!container.contains(event.target)) hide(); });
  container.addEventListener("keydown", event => {
    if (!selection?.hasData || !highlight) return;
    if (event.key === "Escape") hide();
    if (event.key === "Enter" && event.target === container && index >= 0)
      openDay(selection.points[index].to);
    if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      event.preventDefault();
      highlight(index < 0 ? selection.points.length - 1 : index + (event.key === "ArrowLeft" ? -1 : 1));
    }
  });
  new ResizeObserver(() => {
    if (container.clientWidth) draw();
  }).observe(container);
  return data => {
    hide();
    selection = data;
    highlight = hitTest = null;
    draw();
  };
}
