import assert from "node:assert/strict";
import { test } from "node:test";

import { aggregatesFor, autoTitle, labelOf, withName, defaultAgg, describeFilter, emptyChartHint, expectedKind, formattableFields, inheritFormats, pillFor, smartSlot, withFormat, withoutUnfinishedFilters } from "./model.ts";
import type { ColumnView, FilterOp, Report, Visual } from "./types.ts";

const col = (name: string, family: ColumnView["family"], role: ColumnView["role"]): ColumnView => ({
  name,
  data_type: family === "number" ? "BIGINT" : "VARCHAR",
  family,
  role,
});

const revenue = col("revenue", "number", "measure");
const orderId = col("order_id", "number", "dimension");
const region = col("region", "text", "dimension");
const when = col("order_date", "date", "dimension");
const flag = col("churned", "bool", "dimension");

test("text, dates and booleans are never offered Sum or Average", () => {
  for (const family of ["text", "date", "bool", "other"] as const) {
    const aggs = aggregatesFor(family);
    assert.ok(!aggs.includes("sum"), family);
    assert.ok(!aggs.includes("avg"), family);
    assert.ok(aggs.includes("count"), family);
  }
  assert.deepEqual(aggregatesFor("number").slice(0, 2), ["sum", "avg"]);
});

test("the default aggregate fits the field", () => {
  assert.equal(defaultAgg(revenue), "sum");
  assert.equal(defaultAgg(orderId), "count_distinct");
  assert.equal(defaultAgg(region), "count_distinct");
  assert.equal(defaultAgg(when), "count");
  assert.equal(defaultAgg(flag), "count");
  // The default is always one of the offered aggregates.
  for (const c of [revenue, orderId, region, when, flag]) {
    assert.ok(aggregatesFor(c.family).includes(defaultAgg(c)), c.name);
  }
});

test("each chart type says what its shelves hold", () => {
  assert.equal(expectedKind("bar", "x"), "dimension");
  assert.equal(expectedKind("bar", "y"), "measure");
  assert.equal(expectedKind("scatter", "x"), "measure");
  assert.equal(expectedKind("scatter", "color"), "dimension");
  assert.equal(expectedKind("heatmap", "color"), "measure");
  assert.equal(expectedKind("heatmap", "y"), "dimension");
  assert.equal(expectedKind("table", "x"), null);
});

test("a text field dropped on a measure shelf becomes a count, not a sum", () => {
  assert.deepEqual(pillFor(region, "y", "bar"), { field: "region", kind: "measure", agg: "count_distinct" });
  assert.deepEqual(pillFor(orderId, "y", "bar"), { field: "order_id", kind: "measure", agg: "count_distinct" });
  assert.deepEqual(pillFor(when, "y", "line"), { field: "order_date", kind: "measure", agg: "count" });
});

test("a number dropped on a grouping shelf groups by its values", () => {
  assert.deepEqual(pillFor(revenue, "x", "bar"), { field: "revenue", kind: "dimension", agg: "sum" });
});

test("a number on a measure shelf is summed", () => {
  assert.deepEqual(pillFor(revenue, "y", "bar"), { field: "revenue", kind: "measure", agg: "sum" });
  assert.deepEqual(pillFor(revenue, "x", "scatter"), { field: "revenue", kind: "measure", agg: "sum" });
});

test("without a shelf or on a table, numbers are measures and the rest group", () => {
  assert.equal(pillFor(revenue).kind, "measure");
  assert.equal(pillFor(region).kind, "dimension");
  assert.equal(pillFor(region, "x", "table").kind, "dimension");
  assert.equal(pillFor(revenue, "y", "table").kind, "measure");
});

test("a field dropped on the chart goes to the first shelf that suits it", () => {
  const empty = { x: null, y: null, color: null, size: null };
  const full = (field: string, kind: "dimension" | "measure") => ({ field, kind, agg: "sum" as const });
  // Numbers go to Rows, grouping fields to Columns, on an empty bar chart.
  assert.equal(smartSlot("bar", revenue, empty), "y");
  assert.equal(smartSlot("bar", region, empty), "x");
  // With Columns taken, a second grouping field becomes the series (Color).
  assert.equal(smartSlot("bar", when, { ...empty, x: full("region", "dimension") }), "color");
  // A scatter chart takes two numbers before it uses Size.
  assert.equal(smartSlot("scatter", revenue, { ...empty, y: full("units", "measure") }), "x");
  // Size is only offered on a scatter chart.
  const bar = { ...empty, x: full("region", "dimension"), y: full("units", "measure"), color: full("product", "dimension") };
  assert.notEqual(smartSlot("bar", revenue, bar), "size");
  // When every shelf is taken, the field replaces the main shelf of its kind.
  assert.equal(smartSlot("bar", revenue, bar), "y");
});

test("an unfinished chart is described by what to add", () => {
  assert.equal(emptyChartHint("bar", { x: "region" }), "Add a measure to Rows to draw this chart.");
  assert.equal(emptyChartHint("bar", { y: "revenue" }), "Add a field to Columns to draw this chart.");
  assert.equal(emptyChartHint("bar", { x: "region", y: "revenue" }), null);
  assert.equal(emptyChartHint("scatter", { y: "a" }), "Add a measure to Columns to draw this chart.");
  assert.equal(emptyChartHint("heatmap", { x: "a", y: "b" }), "Add a measure to Color to draw this chart.");
  assert.equal(emptyChartHint("table", {}), "Add a field to Columns or Rows to draw this table.");
  assert.equal(emptyChartHint("table", { x: "a" }), null);
});

test("a number format belongs to a field, and other charts of the field start with it", () => {
  const chart = (id: string, agg: "sum" | "count"): Visual => ({
    id,
    title: id,
    dataset: "sales",
    chart: "bar",
    dimensions: ["region"],
    measures: [{ field: "revenue", agg, alias: "revenue_total" }],
    filters: [],
    encodings: { x: "region", y: "revenue_total" },
  });
  assert.deepEqual(formattableFields(chart("a", "sum")), ["revenue"]);
  assert.deepEqual(formattableFields(chart("a", "count")), []);
  const money = withFormat(chart("a", "sum"), "revenue", { style: "currency", compact: undefined });
  assert.deepEqual(money.options, { formats: { revenue: { style: "currency" } } });
  assert.deepEqual(withFormat(money, "revenue", undefined).options, {});
  const blank = { ...chart("b", "sum"), measures: [], encodings: {} };
  assert.deepEqual(inheritFormats(blank, chart("b", "sum"), [money]).options, money.options);
  // Set back to automatic, it stays so.
  assert.equal(inheritFormats(chart("b", "sum"), chart("b", "sum"), [money]).options, undefined);
});

test("a filter's label names its values, and says when they are missing", () => {
  const of = (op: FilterOp, ...values: unknown[]) => describeFilter({ field: "agency", op, values });
  assert.equal(of("in"), "agency: choose a value");
  assert.equal(of("between", 5, ""), "agency: choose a value");
  assert.equal(of("is_not_null"), "agency is not empty");
  assert.equal(of("in", "A"), "agency is A");
  assert.equal(of("in", "A", "B", { param: "p" }), "agency is A, B or @p");
  assert.equal(of("in", ..."ABCDEFG"), "agency is A, B, C, D or 3 more");
  assert.equal(describeFilter({ field: "agency", op: "in", values: [..."ABCDEFG"] }, true), "agency is A, B, C, D, E, F or G");
});

test("filters without values are left out of saved and exported reports", () => {
  const done = { field: "region", op: "eq", values: ["West"] };
  const waiting = { field: "region", op: "in", values: [] };
  const report = (filters: unknown[]) => ({ visuals: [{ id: "a", filters }], dashboards: [{ filters }] }) as unknown as Report;
  assert.deepEqual(withoutUnfinishedFilters(report([done, waiting])), report([done]));
  const finished = report([done]);
  assert.equal(withoutUnfinishedFilters(finished), finished);
});

test("titles say what is measured, then by what, in words", () => {
  const base = { id: "a", title: "", dataset: "d", filters: [], sort: null, limit: null };
  const avg = { field: "total_outlayed_amount", agg: "avg" as const };
  const chart = (over: Partial<Visual>) => ({ ...base, chart: "bar", encodings: {}, dimensions: [], measures: [], ...over }) as Visual;
  const bar = chart({ encodings: { x: "recipient_name", y: "avg_total_outlayed_amount" }, dimensions: ["recipient_name"], measures: [avg] });
  assert.equal(autoTitle(bar), "Average of total outlayed amount by recipient name");
  assert.equal(labelOf(bar, "recipient_name"), "Recipient name");
  const named = withName(bar, "avg_total_outlayed_amount", "Typical award");
  assert.equal(autoTitle(named), "Typical award by recipient name");
  assert.deepEqual(withName(named, "avg_total_outlayed_amount", " ").options, {});
  assert.equal(autoTitle(chart({ chart: "scatter", encodings: { x: "price", y: "VAT_rate" } })), "VAT rate by price");
  assert.equal(autoTitle(chart({ chart: "histogram", encodings: { x: "unit_price", y: "count_unit_price" }, measures: [{ field: "unit_price", agg: "count" }] })), "Distribution of unit price");
  assert.equal(autoTitle(chart({ chart: "table", dimensions: ["region", "product", "day"] })), "Region, product and day");
  assert.equal(autoTitle(chart({})), "Untitled visual");
});

test("a field added to a chart is called what another chart calls it", () => {
  const before = { id: "b", title: "", dataset: "d", chart: "bar", encodings: {}, dimensions: [], measures: [], filters: [] } as Visual;
  const other = withName({ ...before, id: "a", dimensions: ["region"] }, "region", "Sales region");
  const next = { ...before, dimensions: ["region"] };
  assert.equal(labelOf(inheritFormats(before, next, [other]), "region"), "Sales region");
  // Clearing a name in a chart that has the field already keeps it cleared.
  assert.equal(labelOf(inheritFormats(next, next, [other]), "region"), "Region");
});
