import assert from "node:assert/strict";
import { test } from "node:test";

import { applyClick, describeSelections, filtersFor, highlightSpec, picksFromDatum } from "./crossfilter.ts";
import type { Visual } from "./types.ts";

const bars = {
  id: "by_region",
  title: "Units by region",
  dataset: "sales",
  chart: "bar",
  encodings: { x: "region", y: "units", color: "product" },
  dimensions: ["region", "product"],
  measures: [{ field: "units", agg: "sum", alias: "units" }],
  filters: [],
} as unknown as Visual;

test("a click picks the dimensions the mark holds, not its measure", () => {
  assert.deepEqual(picksFromDatum(bars, { region: "North", product: "Widget", units: 7 }), [
    { field: "region", values: ["North"] },
    { field: "product", values: ["Widget"] },
  ]);
  assert.deepEqual(picksFromDatum(bars, { region: null, units: 7 }), []);
  assert.deepEqual(picksFromDatum(bars, null), []);
});

test("clicks replace, toggle off, add with a modifier, and clear on the background", () => {
  const north = [{ field: "region", values: ["North"] }];
  const south = [{ field: "region", values: ["South"] }];
  let s = applyClick({}, "by_region", north, false);
  assert.deepEqual(s, { by_region: north });
  s = applyClick(s, "by_region", south, false);
  assert.deepEqual(s, { by_region: south });
  s = applyClick(s, "by_region", north, true);
  assert.deepEqual(s, { by_region: [{ field: "region", values: ["South", "North"] }] });
  s = applyClick(s, "by_region", south, true);
  assert.deepEqual(s, { by_region: [{ field: "region", values: ["North"] }] });
  s = applyClick(s, "by_region", north, false);
  assert.deepEqual(s, {}, "clicking the picked mark again clears it");
  s = applyClick({ by_region: north, other: south }, "by_region", [], false);
  assert.deepEqual(s, { other: south });
});

test("each chart is filtered by what the other charts picked", () => {
  const selections = {
    by_region: [{ field: "region", values: ["North", "South"] }],
    by_month: [{ field: "month", values: ["2026-01"] }],
  };
  const shared = [{ field: "units", op: "gt" as const, values: [1] }];
  assert.deepEqual(filtersFor("by_region", shared, selections), [
    ...shared,
    { field: "month", op: "eq", values: ["2026-01"] },
  ]);
  assert.deepEqual(filtersFor("table", [], selections), [
    { field: "region", op: "in", values: ["North", "South"] },
    { field: "month", op: "eq", values: ["2026-01"] },
  ]);
  assert.equal(filtersFor("x", shared, {}), shared);
  assert.deepEqual(describeSelections(selections, (v) => v.toUpperCase()), [
    "BY_REGION: region is North or South",
    "BY_MONTH: month is 2026-01",
  ]);
});

test("the clicked chart fades the marks it did not pick", () => {
  const spec = { mark: "bar", encoding: { x: { field: "region" } } };
  const out = highlightSpec(spec, [{ field: "region", values: ["North", "O'Neil"] }]);
  assert.deepEqual((out.encoding as Record<string, unknown>).opacity, {
    condition: { test: `(datum["region"] === "North" || datum["region"] === "O'Neil")`, value: 1 },
    value: 0.3,
  });
  assert.equal(highlightSpec(spec, undefined), spec);
  assert.equal(highlightSpec({ layer: [] }, [{ field: "a", values: [1] }]).layer !== undefined, true);
});
