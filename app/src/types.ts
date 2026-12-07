// Types that mirror the JSON of dv-core (report model) and the app's Tauri commands.

export type Aggregate = "sum" | "avg" | "min" | "max" | "count" | "count_distinct";
export type ChartType =
  | "bar"
  | "line"
  | "area"
  | "combo"
  | "scatter"
  | "pie"
  | "treemap"
  | "histogram"
  | "boxplot"
  | "heatmap"
  | "waterfall"
  | "map"
  | "kpi"
  | "table";

/** How a chart looks. Each option applies to some chart types; the rest ignore it. */
export interface ChartOptions {
  /** Bar: up from the x axis (default) or across. */
  orientation?: "vertical" | "horizontal";
  /** Bar and area with a Color series: stacked (default), side by side, or as shares of 100%. */
  stack?: "stacked" | "grouped" | "percent";
  /** Bar: each bar's value printed on it. */
  labels?: boolean;
  /** Line: no dot on each point. */
  hide_points?: boolean;
  /** Map: no world country outlines behind the data. */
  hide_basemap?: boolean;
  /** Map: Mercator (default) keeps shapes, Equal Earth keeps areas (best for the world). */
  projection?: "mercator" | "equal_earth";
  /** Line and area: a smooth curve. */
  smooth?: boolean;
  /** Pie: a ring. */
  donut?: boolean;
  /** Histogram: about how many bins (default 20). */
  bins?: number;
  /** Where the legend goes (default right). */
  legend?: "right" | "bottom" | "none";
  /** KPI: show the number on a half-circle gauge. */
  gauge?: boolean;
  /** KPI gauge: the value at the end of the dial (default: a round number above the value). */
  gauge_max?: number;
}
/** Filter operators. `between` takes exactly two values: lower, then upper (inclusive). */
export type FilterOp =
  | "eq"
  | "ne"
  | "lt"
  | "le"
  | "gt"
  | "ge"
  | "in"
  | "between"
  | "is_null"
  | "is_not_null"
  | "matches";
/** `row` filters dataset rows before grouping (WHERE); `aggregate` filters measure totals (HAVING). */
export type FilterScope = "row" | "aggregate";
export type ParamType = "string" | "number" | "integer" | "boolean" | "date";
export type Family = "number" | "text" | "date" | "bool" | "other";

/** A `{"param": "<name>"}` reference, written in place of a literal value or limit. */
export interface ParamRef {
  param: string;
}

/** A visual's row limit: a number, or a parameter reference. */
export type Limit = number | ParamRef;

export interface Encodings {
  x?: string | null;
  y?: string | null;
  color?: string | null;
  size?: string | null;
}

export interface Measure {
  field: string;
  agg: Aggregate;
  alias?: string | null;
}

export interface Filter {
  field: string;
  op: FilterOp;
  /** Literals or {"param": name} references. Empty for is_null and is_not_null. */
  values: unknown[];
  /** Omitted for row filters, so existing files serialise unchanged. */
  scope?: FilterScope;
}

export interface Sort {
  by: string;
  direction: "asc" | "desc";
}

export interface Visual {
  id: string;
  title: string;
  dataset: string;
  chart: ChartType;
  encodings: Encodings;
  dimensions: string[];
  measures: Measure[];
  filters: Filter[];
  sort?: Sort | null;
  limit?: Limit | null;
  options?: ChartOptions;
}

export type Source =
  | { name: string; type: "file"; path: string; format: "csv" | "parquet" | "arrow" | "json" | "xlsx" | "geo" }
  | { name: string; type: "database"; kind: "sqlite" | "postgres"; connection: string };

/** A column computed per row from an expression over earlier columns (see docs/reports.md). */
export interface CalculatedField {
  name: string;
  expression: string;
  description?: string | null;
}

export type JoinKind = "inner" | "left" | "right" | "full";

/**
 * How a join key matches: equal (the default), an IP address in a CIDR network, or an IP address
 * between a first and last address.
 */
export type KeyMatch = "equal" | "ip_in_network" | "ip_in_range";

/** One condition of a join: a column of the left side, and a column of `with`. */
export interface JoinKey {
  left: string;
  right: string;
  /** Omitted means equal. */
  match?: KeyMatch;
  /** For `ip_in_range`: the column of `with` with the range's last address. */
  right_end?: string | null;
}

/**
 * Joins the rows so far (the dataset's source, then earlier joins) with `with`, a source or an
 * earlier dataset. Output columns: all left columns, then right columns, renamed `<with>_<col>` on a clash.
 */
export interface Join {
  with: string;
  /** Omitted means inner. */
  kind?: JoinKind;
  /** One or more keys; all must hold. */
  on: JoinKey[];
}

export interface Dataset {
  name: string;
  /** A source name, or the name of an earlier dataset when `joins` is set. */
  source: string;
  sql?: string | null;
  /** Omitted when empty. A joined dataset has no `sql`. */
  joins?: Join[];
  /** Omitted when empty. */
  calculated_fields?: CalculatedField[];
}

/** A report parameter. `type` is omitted when it is implied by `default`. */
export interface Parameter {
  name: string;
  type?: ParamType;
  default?: unknown;
  description?: string | null;
  allowed?: unknown[];
  min?: unknown;
  max?: unknown;
}

export interface Report {
  version: number;
  name: string;
  sources: Source[];
  datasets: Dataset[];
  visuals: Visual[];
  parameters: Parameter[];
  /** Omitted when empty. */
  dashboards?: Dashboard[];
}

/** A visual placed on a dashboard grid. `x` and `y` are 0-based grid units; `w` and `h` are at least 1. */
export interface DashboardItem {
  visual: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

/**
 * A dashboard: visuals on a grid, plus row filters shared by its visuals. A filter
 * applies to every visual whose dataset has its field (see docs/reports.md).
 */
export interface Dashboard {
  id: string;
  title: string;
  columns: number;
  row_height: number;
  items: DashboardItem[];
  /** Omitted when empty. */
  filters?: Filter[];
}

export interface ColumnView {
  name: string;
  data_type: string;
  family: Family;
  role: "measure" | "dimension";
  /** True for columns added by a calculated field. */
  calculated?: boolean;
}

export interface DatasetSchema {
  name: string;
  columns: ColumnView[];
}

export interface AddedDataset {
  source: Source;
  dataset: Dataset;
  columns: ColumnView[];
}

export interface OpenedReport {
  report: Report;
  path: string;
  datasets: DatasetSchema[];
}

/** A Tableau or Power BI file converted to a `.dvz` report and opened. */
export interface ImportedReport {
  opened: OpenedReport;
  /** What could not be converted, one sentence each. */
  warnings: string[];
}

export interface QueryTable {
  columns: { name: string; data_type: string }[];
  rows: (string | null)[][];
}

export interface RenderedVisual {
  id: string;
  title: string;
  spec: Record<string, unknown>;
  notes: string[];
  sql: string;
  row_count: number;
}

export interface ExportSummary {
  files: string[];
  warnings: string[];
}

export interface ApiError {
  kind: "cancelled" | "invalid" | "query" | "source" | "io" | "output" | "internal" | string;
  message: string;
}
