// Pure helpers for a chart drawn from a dv-render Vega-Lite spec: a text summary (the chart's
// accessible name), the values as a table, and the config that lets a chart use the app's
// colours. No React or DOM here, so the node tests can run them. The summary wording follows
// dv-render's summary.rs, so the app and the HTML report describe a chart the same way.

import type { NumberFormat } from "./types";

export type ChartSpec = Record<string, unknown>;

/** Longest summary, in characters. Longer text is cut and ends with "...". */
export const SUMMARY_MAX_CHARS = 250;
/** Rows in the table view. The rest are left out, and the table says so. */
export const TABLE_MAX_ROWS = 200;

export type CellValue = string | number | null;

export interface ChartTable {
  columns: string[];
  /** What people read for each column. */
  labels: string[];
  /** The first TABLE_MAX_ROWS rows, in the order of the spec. */
  rows: CellValue[][];
  totalRows: number;
  truncated: boolean;
  /** True for columns whose values are all numbers (or blank), which the table right-aligns. */
  numeric: boolean[];
  /** How each column's numbers are written, where the chart says. */
  formats: (NumberFormat | undefined)[];
}

export interface SpecReading {
  kind:
    | "bar"
    | "line"
    | "area"
    | "pie"
    | "histogram"
    | "kpi"
    | "scatter"
    | "heatmap"
    | "combo"
    | "treemap"
    | "waterfall"
    | "boxplot"
    | "map"
    | "table"
    | "other";
  rows: Record<string, unknown>[];
  x?: string;
  y?: string;
  color?: string;
  size?: string;
  columns: string[];
  /** Number formats by field. */
  formats: Record<string, NumberFormat>;
  /** What people read for each field. */
  labels: Record<string, string>;
}

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function fieldOf(channel: unknown): string | undefined {
  if (!isRecord(channel) || typeof channel.field !== "string") return undefined;
  return channel.field;
}

/** What kind of chart a spec draws, its channels, and its data rows (in spec order). */
export function readSpec(spec: ChartSpec): SpecReading {
  // A map keeps its rows in its last layer, over a layer of country outlines.
  const rowsOf = (part: unknown) =>
    isRecord(part) && isRecord(part.data) && Array.isArray(part.data.values) ? part.data.values.filter(isRecord) : null;
  const layers = Array.isArray(spec.layer) ? spec.layer : [];
  const data = rowsOf(spec) ?? [...layers].reverse().map(rowsOf).find((rows) => rows !== null) ?? [];

  const formats = (isRecord(spec.usermeta) && isRecord(spec.usermeta.formats) ? spec.usermeta.formats : {}) as Record<string, NumberFormat>;
  const labels = (isRecord(spec.usermeta) && isRecord(spec.usermeta.labels) ? spec.usermeta.labels : {}) as Record<string, string>;

  // dv-render draws a table as one text column per result column, with a row index to keep order.
  if (isRecord(spec.repeat) && Array.isArray(spec.repeat.column)) {
    const columns = spec.repeat.column.filter((c): c is string => typeof c === "string");
    const rows = [...data].sort((a, b) => Number(a.__row ?? 0) - Number(b.__row ?? 0));
    return { kind: "table", rows, columns, formats, labels };
  }

  // dv-render records the chart type and its fields in `usermeta`; layered and pie specs need it.
  const meta = isRecord(spec.usermeta) ? spec.usermeta : null;
  if (meta && typeof meta.chart === "string") {
    const pick = (key: string) => (typeof meta[key] === "string" ? (meta[key] as string) : undefined);
    const kinds = ["bar", "line", "area", "pie", "histogram", "kpi", "scatter", "heatmap", "combo", "treemap", "waterfall", "boxplot", "map"] as const;
    const kind = (kinds as readonly string[]).includes(meta.chart) ? (meta.chart as SpecReading["kind"]) : "other";
    const [x, y, color, size] = [pick("x"), pick("y"), pick("color"), pick("size")];
    const columns = [...new Set([x, y, color, size].filter((c): c is string => Boolean(c)))];
    return { kind, rows: data, x, y, color, size, columns, formats, labels };
  }

  const encoding: Record<string, unknown> = isRecord(spec.encoding) ? spec.encoding : {};
  const mark = typeof spec.mark === "string" ? spec.mark : isRecord(spec.mark) ? spec.mark.type : undefined;
  const kind =
    mark === "bar" ? "bar" : mark === "line" ? "line" : mark === "point" ? "scatter" : mark === "rect" ? "heatmap" : "other";
  const x = fieldOf(encoding.x);
  const y = fieldOf(encoding.y);
  const color = fieldOf(encoding.color);
  const size = fieldOf(encoding.size);
  const columns = [...new Set([x, y, color, size].filter((c): c is string => Boolean(c)))];
  return { kind, rows: data, x, y, color, size, columns, formats, labels };
}

/** A value as it appears in a table or a summary. Non-finite numbers are blank. */
export function toCell(value: unknown): CellValue {
  if (value === null || value === undefined) return null;
  if (typeof value === "number") return Number.isFinite(value) ? value : null;
  if (typeof value === "string") return value;
  if (typeof value === "boolean") return String(value);
  return JSON.stringify(value);
}

const SYMBOLS: Record<string, string> = {
  USD: "$",
  EUR: "€",
  GBP: "£",
  JPY: "¥",
  CNY: "¥",
  INR: "₹",
  KRW: "₩",
  AUD: "A$",
  CAD: "CA$",
  BRL: "R$",
  MXN: "MX$",
};

const UNITS: [number, string][] = [
  [1e12, "T"],
  [1e9, "B"],
  [1e6, "M"],
  [1e3, "K"],
];

/** Whether a style writes a percent sign, whichever way the number is stored. */
export function isPercent(style: NumberFormat["style"]): boolean {
  return style === "percent" || style === "percent_value";
}

/** A value in its field's format. The same rules as dv-render's numfmt::text. */
export function formatValue(format: NumberFormat, value: number): string {
  if (!Number.isFinite(value)) return "";
  const code = format.currency ?? "USD";
  const money = format.style === "currency";
  const percent = isPercent(format.style);
  let size = Math.abs(value) * (format.style === "percent" ? 100 : 1);
  const unit = format.compact && !percent ? UNITS.find(([from]) => size >= from) : undefined;
  if (unit) size /= unit[0];
  let places = format.decimals;
  let trim = false;
  if (places === undefined) {
    trim = Boolean(unit) || !money;
    places = unit || percent ? 1 : money && (code === "JPY" || code === "KRW") ? 0 : 2;
  }
  const [whole, fraction = ""] = size.toFixed(places).split(".");
  const kept = trim ? fraction.replace(/0+$/, "") : fraction;
  const digits = whole!.replace(/\B(?=(\d{3})+$)/g, ",") + (kept ? `.${kept}` : "");
  return `${value < 0 ? "-" : ""}${money ? (SYMBOLS[code] ?? `${code} `) : ""}${digits}${percent ? "%" : (unit?.[1] ?? "")}`;
}

/** A value for a table cell: in its format, or as it is without the noise of binary fractions (0.30000000000000004). */
export function cellText(value: CellValue, format: NumberFormat | undefined): string {
  if (value === null) return "";
  if (typeof value !== "number") return String(value);
  return format ? formatValue(format, value) : String(Number(value.toPrecision(15)));
}

/** Up to two decimals, trailing zeros dropped. Matches dv-render's fmt_number. */
export function formatNumber(value: number): string {
  if (!Number.isFinite(value)) return "n/a";
  if (Number.isInteger(value) && Math.abs(value) < 1e15) return String(value);
  return value.toFixed(2).replace(/\.?0+$/, "");
}

function labelOf(value: unknown): string {
  const cell = toCell(value);
  if (cell === null) return "(blank)";
  return typeof cell === "number" ? formatNumber(cell) : String(cell);
}

function count(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

interface Extreme {
  label: string;
  value: number;
}

/** The highest and lowest finite values of `field`, each labelled. Undefined when there are none. */
function extremes(
  rows: Record<string, unknown>[],
  field: string | undefined,
  label: (row: Record<string, unknown>) => string,
): { high: Extreme; low: Extreme } | undefined {
  if (!field) return undefined;
  let high: Extreme | undefined;
  let low: Extreme | undefined;
  for (const row of rows) {
    const value = row[field];
    if (typeof value !== "number" || !Number.isFinite(value)) continue;
    const item = { label: label(row), value };
    if (!high || value > high.value) high = item;
    if (!low || value < low.value) low = item;
  }
  return high && low ? { high, low } : undefined;
}

function rangeOf(rows: Record<string, unknown>[], field: string | undefined): [number, number] | undefined {
  if (!field) return undefined;
  const values = rows.map((row) => row[field]).filter((v): v is number => typeof v === "number" && Number.isFinite(v));
  if (values.length === 0) return undefined;
  return [Math.min(...values), Math.max(...values)];
}

function extremesText(found: { high: Extreme; low: Extreme } | undefined, show: (value: number) => string): string {
  if (!found) return "";
  return ` Highest: ${found.high.label} ${show(found.high.value)}, lowest: ${found.low.label} ${show(found.low.value)}.`;
}

function summaryText(reading: SpecReading): string {
  const { rows } = reading;
  const n = rows.length;
  /** Writes values of a field in its format. */
  const shown = (field: string | undefined) => {
    const format = field ? reading.formats[field] : undefined;
    return (value: number) => (format ? formatValue(format, value) : formatNumber(value));
  };
  /** What people read for a field, or `other` without one. */
  const name = (field: string | undefined, other: string) => (field ? (reading.labels[field] ?? field) : other);
  switch (reading.kind) {
    case "kpi": {
      const value = rows[0]?.[reading.y ?? ""];
      return `${name(reading.y, "Value")}: ${value === undefined ? "" : typeof value === "number" ? shown(reading.y)(value) : labelOf(value)}.`;
    }
    case "histogram": {
      const range = rangeOf(rows, reading.x);
      const spread = range ? ` Values from ${shown(reading.x)(range[0])} to ${shown(reading.x)(range[1])}.` : "";
      return `Histogram of ${name(reading.x, "value")}.${spread}`;
    }
    case "boxplot": {
      const y = name(reading.y, "value");
      if (!reading.x) return `Box plot of ${y}.`;
      const groups = new Set(rows.map((row) => labelOf(row[reading.x ?? ""]))).size;
      return `Box plot: ${y} by ${name(reading.x, "")}. ${count(groups, "group", "groups")}.`;
    }
    case "bar":
    case "line":
    case "area":
    case "pie":
    case "combo":
    case "treemap":
    case "waterfall": {
      const names = {
        bar: "Bar chart",
        line: "Line chart",
        area: "Area chart",
        pie: "Pie chart",
        combo: "Combo chart",
        treemap: "Treemap",
        waterfall: "Waterfall chart",
      } as const;
      const kind = names[reading.kind];
      const nouns = {
        bar: ["bar", "bars"],
        pie: ["slice", "slices"],
        combo: ["category", "categories"],
        treemap: ["tile", "tiles"],
        waterfall: ["step", "steps"],
        line: ["point", "points"],
        area: ["point", "points"],
      } as const;
      const [one, many] = nouns[reading.kind];
      const noun = count(n, one, many);
      if (reading.kind === "combo" && reading.size) {
        const found = extremes(rows, reading.y, (row) => labelOf(row[reading.x ?? ""]));
        return `${kind}: ${name(reading.y, "value")} (bars) and ${name(reading.size, "")} (line) by ${name(reading.x, "category")}. ${noun}.${extremesText(found, shown(reading.y))}`;
      }
      const found = extremes(rows, reading.y, (row) => {
        const label = labelOf(row[reading.x ?? ""]);
        return reading.color ? `${label} (${labelOf(row[reading.color])})` : label;
      });
      return `${kind}: ${name(reading.y, "value")} by ${name(reading.x, "category")}. ${noun}.${extremesText(found, shown(reading.y))}`;
    }
    case "scatter": {
      const x = name(reading.x, "x");
      const y = name(reading.y, "y");
      let text = `Scatter plot: ${y} against ${x}. ${count(n, "point", "points")}.`;
      const xr = rangeOf(rows, reading.x);
      const yr = rangeOf(rows, reading.y);
      if (xr && yr) {
        text += ` ${x} from ${shown(reading.x)(xr[0])} to ${shown(reading.x)(xr[1])}, ${y} from ${shown(reading.y)(yr[0])} to ${shown(reading.y)(yr[1])}.`;
      }
      return text;
    }
    case "heatmap": {
      const found = extremes(
        rows,
        reading.color,
        (row) => `${labelOf(row[reading.x ?? ""])}, ${labelOf(row[reading.y ?? ""])}`,
      );
      return `Heatmap: ${name(reading.color, "value")} by ${name(reading.x, "x")} and ${name(reading.y, "y")}. ${count(n, "cell", "cells")}.${extremesText(found, shown(reading.color))}`;
    }
    case "map": {
      const what = reading.y ? count(n, "point", "points") : count(n, "shape", "shapes");
      return `Map: ${what}.${reading.color ? ` Coloured by ${name(reading.color, "")}.` : ""}`;
    }
    case "table": {
      const names = reading.columns.length > 0 ? ` Columns: ${reading.columns.map((c) => name(c, "")).join(", ")}.` : "";
      return `Table: ${count(n, "row", "rows")}.${names}`;
    }
    default:
      return `Chart: ${count(n, "value", "values")}.`;
  }
}

/** Cuts text to SUMMARY_MAX_CHARS characters, ending with "..." when it is cut. */
export function capText(text: string): string {
  const chars = [...text];
  if (chars.length <= SUMMARY_MAX_CHARS) return text;
  return `${chars.slice(0, SUMMARY_MAX_CHARS - 3).join("").trimEnd()}...`;
}

/** A one-line text description of a chart, used as its accessible name. Capped at SUMMARY_MAX_CHARS. */
export function chartSummary(spec: ChartSpec): string {
  return capText(summaryText(readSpec(spec)));
}

/** The chart's values as a table, in the spec's order, with rows capped at TABLE_MAX_ROWS. */
export function chartTable(spec: ChartSpec): ChartTable {
  const reading = readSpec(spec);
  const all = reading.rows.map((row) => reading.columns.map((column) => toCell(row[column])));
  const numeric = reading.columns.map((_, index) => {
    const values = all.map((row) => row[index]).filter((v) => v !== null);
    return values.length > 0 && values.every((v) => typeof v === "number");
  });
  return {
    columns: reading.columns,
    labels: reading.columns.map((column) => reading.labels[column] ?? column),
    rows: all.slice(0, TABLE_MAX_ROWS),
    totalRows: all.length,
    truncated: all.length > TABLE_MAX_ROWS,
    numeric,
    formats: reading.columns.map((column) => reading.formats[column]),
  };
}

/** Theme colours read from the app's CSS variables. */
export interface ChartColours {
  text: string;
  muted: string;
  line: string;
  grid: string;
  /** Map: land behind the data, and the lines between countries (the chart's background). */
  land: string;
  background: string;
}

/**
 * The Vega-Lite config that paints a chart in the app's colours, so it reads in light and
 * dark mode. Only text, axis and grid colours are set; the palette and sizes come from the spec.
 */
export function chartThemeConfig(colours: ChartColours): ChartSpec {
  return {
    axis: {
      labelColor: colours.text,
      titleColor: colours.text,
      domainColor: colours.line,
      tickColor: colours.line,
      gridColor: colours.grid,
    },
    legend: { labelColor: colours.text, titleColor: colours.text },
    // KPI numbers, gauge labels and bar values.
    text: { color: colours.text },
    title: { color: colours.text, subtitleColor: colours.muted },
  };
}

/** A deep merge that does not change its inputs. Values in `extra` win. */
export function mergeConfig(base: ChartSpec, extra: ChartSpec): ChartSpec {
  const out: ChartSpec = { ...base };
  for (const [key, value] of Object.entries(extra)) {
    const current = out[key];
    out[key] = isRecord(current) && isRecord(value) ? mergeConfig(current, value) : value;
  }
  return out;
}

/**
 * The spec as the app draws it: the Vega title is left out (the card shows the title), and the
 * theme is merged under the spec's own config. The input is not changed.
 */
/**
 * A map layer in the theme's colours: the world outlines (dv-render names that layer
 * "basemap") as raised surface, and the white lines between shapes as the chart background.
 */
function themedMapLayer(layer: unknown, colours: ChartColours): unknown {
  if (!isRecord(layer) || !isRecord(layer.mark) || layer.mark.type !== "geoshape") return layer;
  const mark: Record<string, unknown> = { ...layer.mark, stroke: colours.background };
  if (layer.name === "basemap") mark.fill = colours.land;
  return { ...layer, mark };
}

export function themedSpec(spec: ChartSpec, theme: ChartSpec, colours?: ChartColours): ChartSpec {
  const out: ChartSpec = { ...spec };
  delete out.title;
  out.config = mergeConfig(theme, isRecord(spec.config) ? spec.config : {});
  if (colours && Array.isArray(spec.layer)) out.layer = spec.layer.map((layer) => themedMapLayer(layer, colours));
  return out;
}
