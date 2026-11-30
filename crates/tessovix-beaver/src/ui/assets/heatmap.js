// The activity of the report by weekday and hour, in the local time of the browser.
// This file uses the shared functions of app.js, which call it. Text goes in text nodes only.
"use strict";

const WEEKDAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const BUSIEST = 5;
// The color part, in percent, of the smallest cell with activity.
const LOWEST_PART = 15;

const clock = (hour) => `${String(hour).padStart(2, "0")}:00`;

// 7 weekdays (Monday first) of 24 cells. The local time of the start of an hour selects its cell.
function weekCells(hours) {
  const week = WEEKDAYS.map((day) =>
    Array.from({ length: 24 }, (_, hour) => ({ day, hour, requests: 0, cost: null })),
  );
  for (const row of hours) {
    const time = new Date(row.start * 1000);
    // A time outside the range of the browser has no cell.
    const cell = week[(time.getDay() + 6) % 7]?.[time.getHours()];
    if (!cell) continue;
    cell.requests += row.requests;
    if (row.cost_usd !== null) cell.cost = (cell.cost ?? 0) + row.cost_usd;
  }
  return week;
}

const cellText = (cell) =>
  `${cell.day} ${clock(cell.hour)}, requests: ${count(cell.requests)}, cost: ${money(cell.cost)}`;

function heatCell(cell, part) {
  const node = element("td");
  const text = cellText(cell);
  node.tabIndex = 0;
  node.title = text;
  node.setAttribute("aria-label", text);
  node.style.setProperty("--part", `${part}%`);
  const show = () => {
    byId("heat-cell").textContent = text;
  };
  node.addEventListener("mouseenter", show);
  node.addEventListener("focus", show);
  return node;
}

function heatTable(week, part) {
  const head = element("tr");
  head.append(element("td"));
  for (let hour = 0; hour < 24; hour += 1) {
    const title = element("th", String(hour).padStart(2, "0"));
    title.scope = "col";
    head.append(title);
  }
  const body = element("tbody");
  week.forEach((cells, day) => {
    const row = element("tr");
    const title = element("th", WEEKDAYS[day]);
    title.scope = "row";
    row.append(title, ...cells.map((cell) => heatCell(cell, part(cell))));
    body.append(row);
  });
  const thead = element("thead");
  thead.append(head);
  byId("heatmap").replaceChildren(thead, body);
}

function legend(measure) {
  const swatches = [0, LOWEST_PART, 40, 70, 100].map((part) => {
    const swatch = element("i");
    swatch.setAttribute("aria-hidden", "true");
    swatch.style.setProperty("--part", `${part}%`);
    return swatch;
  });
  byId("heat-legend").replaceChildren(
    element("span", "Low"),
    ...swatches,
    element("span", "High"),
    element("span", `The color shows the ${measure} of one cell. No color: no activity.`),
  );
}

function heatmap(report) {
  byId("activity").hidden = report.hours.length === 0;
  const week = weekCells(report.hours);
  const cells = week.flat();
  const byCost = cells.some((cell) => cell.cost !== null);
  const value = (cell) => (byCost ? (cell.cost ?? 0) : cell.requests);
  const largest = Math.max(0, ...cells.map(value));
  const part = (cell) => {
    if (cell.requests === 0) return 0;
    const share = largest > 0 ? value(cell) / largest : 0;
    return LOWEST_PART + (100 - LOWEST_PART) * share;
  };
  heatTable(week, part);
  legend(byCost ? "cost" : "requests");
  byId("heat-cell").textContent = "";
  const busiest = cells
    .filter((cell) => cell.requests > 0)
    .sort((a, b) => b.requests - a.requests || (b.cost ?? 0) - (a.cost ?? 0))
    .slice(0, BUSIEST);
  table(
    "busiest",
    ["Hour", "Requests", "Cost"],
    busiest.map((cell) => [
      `${cell.day} ${clock(cell.hour)}`,
      count(cell.requests),
      money(cell.cost),
    ]),
  );
}
