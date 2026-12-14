import { useEffect, useMemo, useRef, useState } from "react";
import embed, { type Result, type VisualizationSpec } from "vega-embed";
import { expressionInterpreter } from "vega-interpreter";
import {
  TABLE_MAX_ROWS,
  cellText,
  chartSummary,
  chartTable,
  chartThemeConfig,
  isRecord,
  readSpec,
  themedSpec,
  type ChartColours,
} from "../chartText";

/** Colours for the chart's text, axes and grid, read from the app's CSS variables (light or dark). */
function readColours(): ChartColours {
  const style = getComputedStyle(document.documentElement);
  const token = (name: string, fallback: string) => style.getPropertyValue(name).trim() || fallback;
  return {
    text: token("--color-text", "#17202b"),
    muted: token("--color-muted", "#5a6676"),
    line: token("--color-muted", "#5a6676"),
    grid: token("--color-border", "#d3d9e1"),
    land: token("--color-surface-2", "#eceff3"),
    background: token("--color-surface", "#ffffff"),
  };
}

/**
 * A number that changes whenever the light or dark theme changes (the system setting, or a
 * class or data-theme on <html>), so charts redraw with the new colours instead of keeping
 * the old theme's text colour on the new background.
 */
function useThemeVersion(): number {
  const [version, setVersion] = useState(0);
  useEffect(() => {
    const bump = () => setVersion((v) => v + 1);
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    media.addEventListener("change", bump);
    const observer = new MutationObserver(bump);
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["class", "data-theme"] });
    return () => {
      media.removeEventListener("change", bump);
      observer.disconnect();
    };
  }, []);
  return version;
}

/**
 * Stretches a single-view chart across its card. Faceted and concatenated charts keep the width
 * dv-render gave them, because "container" width does not apply to them.
 */
function fitWidth(spec: Record<string, unknown>, containerWidth: number): Record<string, unknown> {
  const composite = ["facet", "repeat", "concat", "hconcat", "vconcat"].some((key) => key in spec);
  if (composite || !("mark" in spec || "layer" in spec)) return spec;
  // A map's projection is fitted to its data, which Vega's fit-x sizing collapses: give it the
  // container's width in pixels instead, and redraw when that changes.
  if ("projection" in spec) {
    if (containerWidth <= 0) return spec;
    const layers = Array.isArray(spec.layer) ? spec.layer : [];
    const legend = layers.some((l) => isRecord(l) && isRecord(l.encoding) && "color" in l.encoding);
    return { ...spec, width: Math.max(200, containerWidth - (legend ? 180 : 40)) };
  }
  return { ...spec, width: "container", autosize: { type: "fit-x", contains: "padding" } };
}

/** Whether a spec is a table chart. A table chart is always shown as a table. */
export function isTableSpec(spec: Record<string, unknown>): boolean {
  return readSpec(spec).kind === "table";
}

/**
 * The switch between a chart and its table. Its label names the view it switches to
 * ("Show as table", then "Show as chart"). It is small and sits in a chart's header row,
 * so the owner of the chart renders it and holds its state.
 */
export function ShowTableToggle({
  pressed,
  onToggle,
  className = "",
}: {
  pressed: boolean;
  onToggle: () => void;
  className?: string;
}) {
  return (
    <button
      type="button"
      onClick={onToggle}
      className={`min-h-7 shrink-0 rounded border border-border bg-surface px-2 text-xs font-medium text-text hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent ${className}`}
    >
      {pressed ? "Show as chart" : "Show as table"}
    </button>
  );
}

/**
 * Charts with more rows than this are drawn on a canvas: one element instead of one per mark,
 * which draws and resizes faster. Smaller ones stay SVG, sharp at any zoom.
 */
const CANVAS_ROWS = 5000;

/**
 * Draws a Vega-Lite spec produced by dv-render. With `showTable`, the chart is swapped
 * for an HTML table of the same values. A table chart is always shown as a table.
 * `label`, when given, is a caption above the table; leave it out where the page
 * already shows the chart's title.
 */
export function ChartView({
  spec,
  label,
  showTable = false,
  tall = false,
  onPick,
}: {
  spec: Record<string, unknown>;
  label?: string;
  showTable?: boolean;
  /** A table may grow to the height of the window, less what is around the chart in the builder. */
  tall?: boolean;
  /**
   * Called when a mark is clicked, with its data row (null for a click on the background) and
   * whether Ctrl, Cmd or Shift was held.
   */
  onPick?: (datum: Record<string, unknown> | null, additive: boolean) => void;
}) {
  // The latest handler, so a new one does not redraw the chart.
  const pickRef = useRef(onPick);
  pickRef.current = onPick;
  const pickable = onPick !== undefined;
  const host = useRef<HTMLDivElement>(null);
  const [error, setError] = useState<string | null>(null);
  const isTable = useMemo(() => isTableSpec(spec), [spec]);
  const summary = useMemo(() => chartSummary(spec), [spec]);
  const renderer = useMemo(() => (readSpec(spec).rows.length > CANVAS_ROWS ? "canvas" : "svg"), [spec]);
  const drawn = !isTable && !showTable;
  const theme = useThemeVersion();
  // Maps are drawn at the container's width in pixels (see fitWidth), so they redraw when it
  // changes; other charts follow the container by themselves.
  const isMap = "projection" in spec;
  const [mapWidth, setMapWidth] = useState(0);
  useEffect(() => {
    const element = host.current;
    if (!isMap || !element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => setMapWidth(Math.round(element.clientWidth / 20) * 20));
    observer.observe(element);
    return () => observer.disconnect();
  }, [isMap, drawn]);

  useEffect(() => {
    const element = host.current;
    if (!element) return;
    let current = true;
    let result: Result | undefined;
    setError(null);
    const colours = readColours();
    const themed = fitWidth(themedSpec(spec, chartThemeConfig(colours), colours), element.clientWidth) as VisualizationSpec;
    // The interpreter evaluates Vega expressions without eval, which the desktop app's
    // Content Security Policy (script-src 'self') forbids.
    embed(element, themed, { actions: false, renderer, ast: true, expr: expressionInterpreter })
      .then((embedded) => {
        if (!current) {
          embedded.finalize();
          return;
        }
        result = embedded;
        if (pickable) {
          element.style.cursor = "pointer";
          embedded.view.addEventListener("click", (event, item) => {
            const mouse = event as MouseEvent;
            const additive = mouse.ctrlKey || mouse.metaKey || mouse.shiftKey;
            const datum = (item as { datum?: Record<string, unknown> } | null | undefined)?.datum ?? null;
            pickRef.current?.(datum, additive);
          });
        }
      })
      .catch((err: unknown) => {
        if (current) setError(err instanceof Error ? err.message : String(err));
      });
    return () => {
      current = false;
      result?.finalize();
    };
  }, [spec, drawn, theme, mapWidth, pickable, renderer]);

  return (
    <div className="flex flex-col gap-2">
      {drawn ? (
        // The summary goes on a wrapper: vega-embed replaces the role and label of the element it draws in.
        <div role="img" aria-label={summary} className="w-full">
          <div ref={host} aria-hidden="true" className="chart-host w-full overflow-x-auto" />
        </div>
      ) : (
        <DataTable spec={spec} caption={label} tall={tall} />
      )}
      {error && <p role="alert" className="text-sm text-danger">The chart could not be drawn: {error}</p>}
    </div>
  );
}

/**
 * The values of a chart as an HTML table: an optional caption, sticky headers, zebra rows and
 * right-aligned numbers. It is as wide as its content, so a row's values stay side by side.
 */
function DataTable({ spec, caption, tall }: { spec: Record<string, unknown>; caption?: string; tall: boolean }) {
  const table = useMemo(() => chartTable(spec), [spec]);
  return (
    <div className="flex flex-col gap-1">
      <div
        className={`w-fit max-w-full overflow-auto rounded border border-border ${tall ? "max-h-[max(24rem,calc(100vh-26rem))]" : "max-h-96"}`}
      >
        <table className="border-collapse text-sm text-text">
          {caption && <caption className="caption-top px-2 py-1.5 text-left text-sm font-medium">{caption}</caption>}
          <thead>
            <tr>
              {table.columns.map((column, index) => (
                <th
                  key={column}
                  scope="col"
                  className={`sticky top-0 z-10 bg-surface-2 px-3 py-1.5 font-semibold ${table.numeric[index] ? "text-right" : "text-left"}`}
                >
                  {table.labels[index]}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {table.rows.map((row, rowIndex) => (
              <tr key={rowIndex} className="even:bg-surface-2/60">
                {row.map((cell, index) => (
                  <td
                    key={index}
                    className={`border-t border-border px-3 py-1 align-top ${table.numeric[index] ? "text-right tabular-nums" : "text-left"}`}
                  >
                    {cellText(cell, table.formats[index])}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {table.truncated && (
        <p className="text-sm text-muted">
          Showing first {TABLE_MAX_ROWS} of {table.totalRows} rows.
        </p>
      )}
    </div>
  );
}
