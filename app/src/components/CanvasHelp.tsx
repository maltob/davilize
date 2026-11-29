import type { ChartType, ColumnView, Visual } from "../types";
import { pillFor, pillLabel, type Pill } from "../model";
import { Icon } from "./icons";

/** More categories than this on Columns make bars and labels too thin to read. */
export const CROWDED = 50;

/**
 * The empty chart: what to do, and a few starting charts built from the dataset's own fields
 * (a measure, or a row count, by each of the first few dimensions), like Tableau's Show Me.
 */
export function StartChart({
  columns,
  chart,
  onPick,
}: {
  columns: ColumnView[];
  chart: ChartType;
  onPick: (x: Pill, y: Pill) => void;
}) {
  const dimensions = columns.filter((c) => c.role === "dimension" && (c.family === "text" || c.family === "date"));
  const measure = columns.find((c) => c.role === "measure");
  const ideas = dimensions.slice(0, 3).map((d) => {
    const x = pillFor(d, "x", chart);
    const y: Pill = measure ? pillFor(measure, "y", chart) : { field: d.name, kind: "measure", agg: "count" };
    const label = measure ? `${pillLabel(y)} by ${d.name}` : `Number of rows by ${d.name}`;
    return { x, y, label };
  });
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-3 py-10 text-center">
      <Icon name="chart" size={28} className="text-muted" />
      <div>
        <p className="text-sm font-semibold text-text">Start a chart</p>
        <p role="status" className="text-sm text-muted">
          Drag a field to Columns or Rows, or use the + beside it.
        </p>
      </div>
      {ideas.length > 0 && (
        <div className="flex flex-col items-center gap-1.5">
          <p className="text-xs text-muted">Or start from one of these:</p>
          <div className="flex flex-wrap justify-center gap-2">
            {ideas.map((idea) => (
              <button
                key={idea.label}
                type="button"
                onClick={() => onPick(idea.x, idea.y)}
                className="min-h-8 rounded-md border border-border bg-surface px-3 text-sm text-text hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-accent"
              >
                {idea.label}
              </button>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

/**
 * Says when a bar or line chart has too many categories to read, and offers the two usual
 * fixes: keep the top 20, or filter the field.
 */
export function CrowdedNote({
  visual,
  rows,
  onLimit,
  onFilter,
}: {
  visual: Visual;
  rows: number;
  onLimit: () => void;
  onFilter: () => void;
}) {
  const field = visual.encodings.x;
  if (!field || (visual.chart !== "bar" && visual.chart !== "line") || rows <= CROWDED || visual.limit) return null;
  const action =
    "min-h-7 rounded-md border border-border bg-surface px-2 text-xs font-medium text-text hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-accent";
  return (
    <div role="note" className="flex flex-wrap items-center gap-2 rounded-md bg-surface-2 px-3 py-2 text-sm text-text">
      <Icon name="warning" size={15} className="text-muted" />
      <span className="min-w-0 flex-1">
        {field} has {rows.toLocaleString()} values, so the chart is hard to read.
      </span>
      <button type="button" className={action} onClick={onLimit}>
        Show top 20
      </button>
      <button type="button" className={action} onClick={onFilter}>
        Filter {field}
      </button>
    </div>
  );
}
