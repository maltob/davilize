import assert from "node:assert/strict";
import { test } from "node:test";

import type { Pill, Slots } from "./model.ts";
import { isTopPick, recommendCharts, suggestCharts, whyNot } from "./recommend.ts";
import type { ColumnView } from "./types.ts";

const col = (name: string, family: ColumnView["family"], role: ColumnView["role"]): ColumnView => ({
  name,
  data_type: family === "number" ? "BIGINT" : family === "date" ? "DATE" : "VARCHAR",
  family,
  role,
});
const columns = [
  col("region", "text", "dimension"),
  col("product", "text", "dimension"),
  col("order_date", "date", "dimension"),
  col("revenue", "number", "measure"),
  col("units", "number", "measure"),
];
const empty: Slots = { x: null, y: null, color: null, size: null };
const dim = (field: string): Pill => ({ field, kind: "dimension", agg: "sum" });
const sum = (field: string): Pill => ({ field, kind: "measure", agg: "sum" });
const charts = (slots: Slots, categories?: number) => recommendCharts(slots, columns, categories).map((r) => r.label);

test("a date by a measure is a line first", () => {
  assert.deepEqual(charts({ ...empty, x: dim("order_date"), y: sum("revenue") }), ["Line", "Area", "Bar"]);
});

test("a few categories suggest bars and a pie; many suggest bars across", () => {
  const slots = { ...empty, x: dim("region"), y: sum("revenue") };
  assert.deepEqual(charts(slots, 4), ["Bar", "Pie", "Bars across", "Treemap"]);
  assert.deepEqual(charts(slots, 9), ["Bar", "Bars across", "Treemap"]);
  const many = recommendCharts(slots, columns, 40);
  assert.equal(many[0]!.label, "Bars across");
  assert.deepEqual(many[0]!.options, { orientation: "horizontal" });
});

test("two measures are a scatter, one alone a KPI", () => {
  const raw = (field: string): Pill => ({ field, kind: "measure", agg: "raw" });
  assert.deepEqual(charts({ ...empty, x: raw("units"), y: raw("revenue") }), ["Scatter"]);
  assert.deepEqual(charts({ ...empty, y: sum("revenue") }), ["KPI"]);
});

test("a series on Color suggests stacked and side-by-side bars", () => {
  const recs = recommendCharts({ ...empty, x: dim("region"), y: sum("revenue"), color: dim("product") }, columns);
  assert.deepEqual(
    recs.map((r) => [r.chart, r.options?.stack ?? null]),
    [
      ["bar", null],
      ["bar", "grouped"],
      ["heatmap", null],
    ],
  );
});

test("a number counted per value is a histogram", () => {
  const slots = { ...empty, x: dim("units"), y: { field: "units", kind: "measure", agg: "count" } as Pill };
  assert.equal(charts(slots)[0], "Histogram");
});

test("the current chart is the top pick only with the options that make it", () => {
  const top = { chart: "bar" as const, label: "Bars across", options: { orientation: "horizontal" as const } };
  assert.equal(isTopPick(top, "bar", {}), false);
  assert.equal(isTopPick(top, "bar", { orientation: "horizontal", labels: true }), true);
  assert.equal(isTopPick(undefined, "pie", {}), true);
});

test("types that cannot draw the shelves say why; nothing on the shelves dims nothing", () => {
  assert.equal(whyNot("scatter", empty), null);
  const slots = { ...empty, x: dim("region"), y: sum("revenue") };
  assert.equal(whyNot("bar", slots), null);
  assert.equal(whyNot("pie", slots), null);
  // A heatmap needs a measure on Color.
  assert.match(whyNot("heatmap", slots) ?? "", /Color/);
  // Switching to KPI takes the category off, so it can draw.
  assert.equal(whyNot("kpi", slots), null);
});

test("starter charts are built from the dataset's own fields", () => {
  const ideas = suggestCharts(columns);
  assert.deepEqual(
    ideas.map((i) => [i.chart, i.label]),
    [
      ["line", "revenue over order_date"],
      ["bar", "revenue by region"],
      ["kpi", "Total revenue"],
      ["scatter", "units against revenue"],
    ],
  );
  // Without a measure, rows are counted.
  const counted = suggestCharts([col("region", "text", "dimension")]);
  assert.deepEqual(counted.map((i) => i.label), ["Number of rows by region"]);
  assert.equal(counted[0]!.slots.y?.agg, "count");
});

test("switching chart type keeps a named measure and its sort", async () => {
  const { switchChart } = await import("./model.ts");
  const visual = {
    id: "v",
    title: "",
    dataset: "sales",
    chart: "bar" as const,
    encodings: { x: "region", y: "total_revenue" },
    dimensions: ["region"],
    measures: [{ field: "revenue", agg: "sum" as const, alias: "total_revenue" }],
    filters: [],
    sort: { by: "total_revenue", direction: "desc" as const },
  };
  const pie = switchChart(visual, "pie");
  assert.equal(pie.chart, "pie");
  assert.deepEqual(pie.measures, visual.measures);
  assert.deepEqual(pie.sort, visual.sort);
  // A KPI takes the category off, which rewrites the shelves: the measure gets its plain
  // name, and the sort on the old name is dropped instead of breaking the chart.
  const kpi = switchChart(visual, "kpi");
  assert.equal(kpi.encodings.x, null);
  assert.equal(kpi.encodings.y, "sum_revenue");
  assert.equal(kpi.sort, null);
});

test("raw values of a number are a box plot; a second measure on Line is a combo", () => {
  const raw = (field: string): Pill => ({ field, kind: "measure", agg: "raw" });
  assert.deepEqual(charts({ ...empty, x: raw("region"), y: raw("revenue") }), ["Box plot", "Scatter"]);
  assert.deepEqual(charts({ ...empty, y: raw("revenue") }), ["Box plot"]);
  assert.equal(charts({ ...empty, x: dim("region"), y: sum("revenue"), size: sum("units") })[0], "Combo");
});

test("a box plot takes the totals off its shelves", async () => {
  const { slotsForChart, emptyChartHint } = await import("./model.ts");
  const slots = slotsForChart("boxplot", { ...empty, x: dim("region"), y: sum("revenue") });
  assert.deepEqual([slots.x?.agg, slots.y?.agg], ["raw", "raw"]);
  assert.equal(emptyChartHint("boxplot", slots), null);
  assert.match(emptyChartHint("combo", { x: dim("region"), y: sum("revenue") }) ?? "", /Line/);
});

test("leaving a box plot totals its fields again", async () => {
  const { slotsForChart } = await import("./model.ts");
  const raw = (field: string): Pill => ({ field, kind: "measure", agg: "raw" });
  const bar = slotsForChart("bar", { ...empty, x: raw("region"), y: raw("revenue") });
  assert.deepEqual(bar.x, dim("region"));
  assert.deepEqual(bar.y, sum("revenue"));
  // A scatter keeps raw values.
  assert.equal(slotsForChart("scatter", { ...empty, x: raw("units"), y: raw("revenue") }).y?.agg, "raw");
});

test("countries by a measure suggest a map first, then bars", () => {
  const withCountry = [...columns, col("country", "text", "dimension")];
  const labels = recommendCharts({ ...empty, x: dim("country"), y: sum("revenue") }, withCountry, 5).map((r) => r.label);
  assert.equal(labels[0], "Map");
  assert.ok(labels.includes("Bar"));
});

test("a geo file's geometry, or longitude and latitude, suggest a map", () => {
  assert.equal(charts({ ...empty, x: dim("geom") })[0], "Map");
  assert.equal(charts({ ...empty, x: dim("lon"), y: dim("lat") })[0], "Map");
});
