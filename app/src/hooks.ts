import { useEffect, useState, useSyncExternalStore } from "react";
import { api, toApiError } from "./api";
import type { ApiError, Filter, Parameter, RenderedVisual, Visual } from "./types";
import { emptyChartHint, filterReady, hasFields, requestValues } from "./model";

export interface RenderState {
  loading: boolean;
  result: RenderedVisual | null;
  error: ApiError | null;
  /** What to add before the chart can be drawn; set instead of an error while shelves are incomplete. */
  hint?: string;
}

/** Counts Refresh data: every chart and table reads its rows again when it changes. */
let dataVersion = 0;
const dataListeners = new Set<() => void>();

export function bumpDataVersion(): void {
  dataVersion += 1;
  for (const listener of dataListeners) listener();
}

function useDataVersion(): number {
  return useSyncExternalStore(
    (listener) => {
      dataListeners.add(listener);
      return () => dataListeners.delete(listener);
    },
    () => dataVersion,
  );
}

const IDLE: RenderState = { loading: false, result: null, error: null };

/**
 * Runs a visual through the backend whenever it changes or a parameter value changes.
 * Results from older requests are ignored, and `delay` debounces fast edits to the shelves.
 * While `blocked` (a parameter value is invalid) nothing is sent; the reason is shown instead.
 * With `dashboardFilters`, the visual is run as placed on a dashboard (shared filters added).
 */
export function useRender(
  visual: Visual | null,
  delay: number,
  parameters: Parameter[],
  values: Record<string, string>,
  blocked: boolean,
  dashboardFilters: Filter[] | null = null,
): RenderState {
  const [state, setState] = useState<RenderState>(IDLE);
  const requested = requestValues(parameters, values);
  const valuesKey = JSON.stringify(requested);
  const parametersKey = JSON.stringify(parameters);
  const filtersKey = JSON.stringify(dashboardFilters);
  const version = useDataVersion();
  useEffect(() => {
    if (!visual || !hasFields(visual)) {
      setState(IDLE);
      return;
    }
    const hint = emptyChartHint(visual.chart, visual.encodings);
    if (hint && visual.chart !== "table") {
      // Not an error: the chart is simply not finished, so do not send it to the engine.
      setState({ loading: false, result: null, error: null, hint });
      return;
    }
    if (blocked) {
      setState({
        loading: false,
        result: null,
        error: { kind: "invalid", message: "Fix the parameter values above to run this chart." },
      });
      return;
    }
    let current = true;
    setState((prev) => ({ ...prev, loading: true }));
    const timer = window.setTimeout(() => {
      // A filter still waiting for its values does not apply yet; its label says so.
      const ready = { ...visual, filters: visual.filters.filter(filterReady) };
      const request = dashboardFilters
        ? api.renderDashboardVisual(ready, dashboardFilters.filter(filterReady), parameters, requested)
        : api.renderVisual(ready, parameters, requested);
      request
        .then((result) => {
          if (current) setState({ loading: false, result, error: null });
        })
        .catch((err: unknown) => {
          if (current) setState({ loading: false, result: null, error: toApiError(err) });
        });
    }, delay);
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
    // `requested` and `parameters` are represented by their JSON keys, which keeps
    // the effect from re-running on every render when the objects are new but equal.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [visual, delay, valuesKey, parametersKey, blocked, filtersKey, version]);
  return state;
}

export interface TableState {
  loading: boolean;
  table: import("./types").QueryTable | null;
  error: ApiError | null;
}

/** Loads the preview or the profile of a dataset, ignoring stale responses. */
export function useDatasetTable(
  dataset: string | null,
  mode: "preview" | "profile" | "search",
  query = "",
): TableState {
  const [state, setState] = useState<TableState>({ loading: false, table: null, error: null });
  const words = mode === "search" ? query.trim() : "";
  const version = useDataVersion();
  useEffect(() => {
    if (!dataset || (mode === "search" && !words)) {
      setState({ loading: false, table: null, error: null });
      return;
    }
    let current = true;
    setState({ loading: true, table: null, error: null });
    // A search waits for typing to pause.
    const timer = setTimeout(
      () => {
        Promise.resolve()
          .then(() =>
            mode === "preview"
              ? api.previewDataset(dataset, 500)
              : mode === "profile"
                ? api.profileDataset(dataset)
                : api.searchDataset(dataset, words, 500),
          )
          .then((table) => {
            if (current) setState({ loading: false, table, error: null });
          })
          .catch((err: unknown) => {
            if (current) setState({ loading: false, table: null, error: toApiError(err) });
          });
      },
      mode === "search" ? 300 : 0,
    );
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [dataset, mode, words, version]);
  return state;
}
