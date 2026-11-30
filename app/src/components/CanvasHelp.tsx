import type { ChartOptions, ChartType, ColumnView, Visual } from "../types";
import { suggestCharts, type Recommendation, type StarterChart } from "../recommend";
import { ChartIcon, Icon } from "./icons";

/** More categories than this on Columns make bars and labels too thin to read. */
export const CROWDED = 50;

/**
 * The empty chart: what to do, and a few starting charts built from the dataset's own fields
 * (a measure over a date, by a category, as a total, against another), like Tableau's Show Me.
 */
export function StartChart({ columns, onPick }: { columns: ColumnView[]; onPick: (idea: StarterChart) => void }) {
  const ideas = suggestCharts(columns);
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
                onClick={() => onPick(idea)}
                className="inline-flex min-h-8 items-center gap-1.5 rounded-md border border-border bg-surface px-3 text-sm text-text hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-accent"
              >
                <span className="text-muted [&_svg]:m-0">
                  <ChartIcon chart={idea.chart} />
                </span>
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
 * Other ways to show the same fields, one click each, like Tableau's Show Me: "Try: Pie ·
 * Bars across". The current chart is left out; undo takes a switch back.
 */
export function TryCharts({
  visual,
  recommendations,
  onPick,
}: {
  visual: Visual;
  recommendations: Recommendation[];
  onPick: (rec: Recommendation) => void;
}) {
  const current = visual.options ?? {};
  const others = recommendations
    .filter((r) => !(r.chart === visual.chart && sameStyle(r.chart, r.options, current)))
    .slice(0, 3);
  if (others.length === 0) return null;
  return (
    <div role="group" aria-label="Try another chart" className="flex flex-wrap items-center gap-1.5 text-xs text-muted">
      <span>Try:</span>
      {others.map((rec) => (
        <button
          key={rec.label}
          type="button"
          onClick={() => onPick(rec)}
          className="inline-flex min-h-6 items-center gap-1 rounded-md border border-border bg-surface px-2 font-medium text-text hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-accent [&_svg]:m-0"
        >
          <ChartIcon chart={rec.chart} />
          {rec.label}
        </button>
      ))}
    </div>
  );
}

/** Whether the chart already has a recommendation's look: bar direction, and stacking on bars and areas. */
function sameStyle(chart: ChartType, wanted: ChartOptions | undefined, current: ChartOptions): boolean {
  const direction = chart !== "bar" || (wanted?.orientation ?? "vertical") === (current.orientation ?? "vertical");
  const stacking =
    (chart !== "bar" && chart !== "area") || (wanted?.stack ?? "stacked") === (current.stack ?? "stacked");
  return direction && stacking;
}

/** The shelves and options after picking a recommendation: its direction and stacking, the rest kept. */
export function applyRecommendation(visual: Visual, rec: Recommendation): { options: ChartOptions } {
  const { orientation: _o, stack: _s, ...rest } = visual.options ?? {};
  return { options: { ...rest, ...rec.options } };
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
  if (!field || !["bar", "line", "area"].includes(visual.chart) || rows <= CROWDED || visual.limit) return null;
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
