// Chart recommendations, worked out from the fields on the shelves the way Tableau's Show Me
// does: a date by a measure is a line, a few categories by a measure is a bar (or a pie), two
// measures are a scatter, one measure on its own is a KPI. Pure and offline: no data leaves the
// page, and nothing here runs a query.

import { emptyChartHint, slotsForChart, type Pill, type Slots } from "./model.ts";
import type { ChartOptions, ChartType, ColumnView } from "./types.ts";

export interface Recommendation {
  chart: ChartType;
  /** Style that goes with it, e.g. bars across for long category names. */
  options?: ChartOptions;
  /** Button text: "Line", "Bars across", "Pie". */
  label: string;
}

/** More categories than this read better as bars across, with room for their names. */
export const MANY_CATEGORIES = 12;
/** A pie is only offered for this many categories or fewer. */
export const PIE_MAX = 6;

const familyOf = (columns: ColumnView[], pill: Pill | null) =>
  pill ? columns.find((c) => c.name === pill.field)?.family : undefined;

/**
 * The chart types that suit the fields on the shelves, best first. `categories` is how many
 * values the field on Columns has in the current result, when known.
 */
export function recommendCharts(slots: Slots, columns: ColumnView[], categories?: number): Recommendation[] {
  const { x, y, color } = slots;
  const xFamily = familyOf(columns, x);
  const out: Recommendation[] = [];
  const add = (chart: ChartType, label: string, options?: ChartOptions) => {
    if (!out.some((r) => r.chart === chart && JSON.stringify(r.options ?? {}) === JSON.stringify(options ?? {}))) {
      out.push(options ? { chart, label, options } : { chart, label });
    }
  };

  // Shapes from a geo file, or a longitude and a latitude: a map.
  const isLon = (p: Pill | null) => Boolean(p && /^(lon|lng|long|longitude)$/i.test(p.field));
  const isLat = (p: Pill | null) => Boolean(p && /^(lat|latitude)$/i.test(p.field));
  const isCountry = (p: Pill | null) =>
    Boolean(p && p.kind === "dimension" && /^(country|countries|nation|country_?(name|code)|iso_?[23]|iso_?a[23]|iso_?code)$/i.test(p.field));
  if (x?.field === "geom" || (isLon(x) && isLat(y))) {
    add("map", "Map");
    add("table", "Table");
    return out;
  }
  // Countries by a measure: a map first, then the usual bars.
  if (isCountry(x) && (!y || y.kind === "measure")) add("map", "Map");
  // One measure and nothing to group by: a single number.
  if (y?.kind === "measure" && y.agg !== "raw" && !x && !color) {
    add("kpi", "KPI");
    return out;
  }
  // The rows of one number field counted per value: how its values are spread.
  if (x && y && x.kind === "dimension" && xFamily === "number" && y.field === x.field && y.agg === "count") {
    add("histogram", "Histogram");
    add("bar", "Bar");
    return out;
  }
  // Raw values of one field, grouped or not: how they are spread.
  if (y?.kind === "measure" && y.agg === "raw" && (!x || x.agg === "raw") && !color && familyOf(columns, y) === "number") {
    if (!x || familyOf(columns, x) !== "number") {
      add("boxplot", "Box plot");
      if (x) add("scatter", "Scatter");
      return out;
    }
  }
  // A category with two measures: bars and a line.
  if (x?.kind === "dimension" && y?.kind === "measure" && slots.size?.kind === "measure") {
    add("combo", "Combo");
  }
  // Two measures: one against the other.
  if (x?.kind === "measure" && y?.kind === "measure") {
    add("scatter", "Scatter");
    return out;
  }
  // Two groupings and a measure on Color: a grid of cells.
  if (x?.kind === "dimension" && y?.kind === "dimension" && color?.kind === "measure") {
    add("heatmap", "Heatmap");
    add("table", "Table");
    return out;
  }
  if (x?.kind === "dimension" && y?.kind === "measure") {
    if (xFamily === "date") {
      add("line", "Line");
      add("area", color ? "Stacked area" : "Area");
      add("bar", "Bar");
      return out;
    }
    if (color?.kind === "dimension") {
      add("bar", "Stacked bar");
      add("bar", "Side by side", { stack: "grouped" });
      add("heatmap", "Heatmap");
      return out;
    }
    if (categories !== undefined && categories > MANY_CATEGORIES) {
      add("bar", "Bars across", { orientation: "horizontal" });
      add("treemap", "Treemap");
      add("bar", "Bar");
      return out;
    }
    add("bar", "Bar");
    if (categories === undefined || categories <= PIE_MAX) add("pie", "Pie");
    add("bar", "Bars across", { orientation: "horizontal" });
    add("treemap", "Treemap");
    return out;
  }
  return out;
}

/** Whether the current chart is already the first recommendation (type and the options that matter). */
export function isTopPick(top: Recommendation | undefined, chart: ChartType, options: ChartOptions | undefined): boolean {
  if (!top) return true;
  if (top.chart !== chart) return false;
  return Object.entries(top.options ?? {}).every(([key, value]) => (options as Record<string, unknown> | undefined)?.[key] === value);
}

/**
 * Why a chart type cannot draw these shelves (after the switch adapts them), or null when it
 * can. The gallery dims the types that cannot, and says why in their tooltip.
 */
export function whyNot(chart: ChartType, slots: Slots): string | null {
  if (!slots.x && !slots.y && !slots.color) return null;
  return emptyChartHint(chart, slotsForChart(chart, slots));
}

export interface StarterChart {
  chart: ChartType;
  slots: Slots;
  label: string;
}

/**
 * A few charts to start from, built from a dataset's own fields: a measure over a date, a
 * measure by a category, the total as a KPI, one measure against another, and how a number
 * is spread. With no measures, the rows are counted.
 */
export function suggestCharts(columns: ColumnView[], limit = 4): StarterChart[] {
  const measures = columns.filter((c) => c.role === "measure" && c.family === "number");
  const dates = columns.filter((c) => c.family === "date");
  const texts = columns.filter((c) => c.role === "dimension" && c.family === "text");
  const measure = measures[0];
  const empty: Slots = { x: null, y: null, color: null, size: null };
  const dim = (field: string): Pill => ({ field, kind: "dimension", agg: "sum" });
  const sum = (field: string): Pill => ({ field, kind: "measure", agg: "sum" });
  const count = (field: string): Pill => ({ field, kind: "measure", agg: "count" });
  const out: StarterChart[] = [];

  const value = measure ? sum(measure.name) : null;
  const valueName = (by: string) => (measure ? `${measure.name} by ${by}` : `Number of rows by ${by}`);
  const valueFor = (field: string) => value ?? count(field);
  if (dates[0]) {
    out.push({
      chart: "line",
      slots: { ...empty, x: dim(dates[0].name), y: valueFor(dates[0].name) },
      label: measure ? `${measure.name} over ${dates[0].name}` : `Rows over ${dates[0].name}`,
    });
  }
  for (const text of texts.slice(0, dates[0] ? 1 : 2)) {
    out.push({ chart: "bar", slots: { ...empty, x: dim(text.name), y: valueFor(text.name) }, label: valueName(text.name) });
  }
  if (measure) {
    out.push({ chart: "kpi", slots: { ...empty, y: sum(measure.name) }, label: `Total ${measure.name}` });
  }
  if (measures[1] && measure) {
    out.push({
      chart: "scatter",
      slots: { ...empty, x: { field: measure.name, kind: "measure", agg: "raw" }, y: { field: measures[1].name, kind: "measure", agg: "raw" } },
      label: `${measures[1].name} against ${measure.name}`,
    });
  }
  if (measure) {
    out.push({
      chart: "histogram",
      slots: { ...empty, x: dim(measure.name), y: count(measure.name) },
      label: `How ${measure.name} is spread`,
    });
  }
  return out.slice(0, limit);
}
