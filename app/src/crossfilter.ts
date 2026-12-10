// Click-to-filter on dashboards: clicking a mark in one chart filters the other charts on the
// dashboard to the values it stands for (its category, its date, its colour series). The chart
// that was clicked keeps all its data, so it still shows what was picked among the rest.

import type { Filter, Visual } from "./types";

/** One field picked in one chart, with the values picked for it. */
export interface Pick {
  field: string;
  values: unknown[];
}

/** What each chart has picked, by visual id. A chart with nothing picked has no entry. */
export type Selections = Record<string, Pick[]>;

/** A value a filter can compare with: text, numbers and booleans. Dates arrive as text. */
function usable(value: unknown): boolean {
  return typeof value === "string" || typeof value === "number" || typeof value === "boolean";
}

/**
 * The fields a click on a mark picks: each of the visual's dimensions that the mark's data row
 * holds. Measures are left out (a bar's height is not a category), and so are empty values.
 */
export function picksFromDatum(visual: Visual, datum: Record<string, unknown> | null | undefined): Pick[] {
  if (!datum) return [];
  const picks: Pick[] = [];
  for (const field of visual.dimensions ?? []) {
    if (!(field in datum)) continue;
    const value = datum[field];
    if (!usable(value)) continue;
    picks.push({ field, values: [value] });
  }
  return picks;
}

const same = (a: unknown, b: unknown) => a === b;

/**
 * The selections after a click in `visual`. A plain click replaces what that chart picked, or
 * clears it when the same mark is clicked again. With `additive` (Ctrl, Cmd or Shift), the
 * clicked values are added to the chart's picks, or taken out if they were already there.
 * An empty `picks` (a click on the background) clears the chart's selection.
 */
export function applyClick(selections: Selections, visual: string, picks: Pick[], additive: boolean): Selections {
  const next = { ...selections };
  const current = selections[visual] ?? [];
  if (picks.length === 0) {
    delete next[visual];
    return next;
  }
  const isCurrent =
    current.length === picks.length &&
    picks.every((p) => current.some((c) => c.field === p.field && c.values.length === 1 && same(c.values[0], p.values[0])));
  if (!additive) {
    if (isCurrent) delete next[visual];
    else next[visual] = picks;
    return next;
  }
  // Additive: toggle each picked value within its field.
  const merged: Pick[] = current.map((c) => ({ field: c.field, values: [...c.values] }));
  for (const pick of picks) {
    const existing = merged.find((m) => m.field === pick.field);
    const value = pick.values[0];
    if (!existing) {
      merged.push({ field: pick.field, values: [value] });
    } else if (existing.values.some((v) => same(v, value))) {
      existing.values = existing.values.filter((v) => !same(v, value));
    } else {
      existing.values.push(value);
    }
  }
  const kept = merged.filter((m) => m.values.length > 0);
  if (kept.length === 0) delete next[visual];
  else next[visual] = kept;
  return next;
}

/**
 * The filters for one chart on the dashboard: the dashboard's own filters, plus what every other
 * chart has picked. Charts whose dataset lacks a picked field ignore that filter (as with the
 * dashboard's filters).
 */
export function filtersFor(visual: string, dashboardFilters: Filter[], selections: Selections): Filter[] {
  const added: Filter[] = [];
  for (const [source, picks] of Object.entries(selections)) {
    if (source === visual) continue;
    for (const pick of picks) {
      added.push(
        pick.values.length === 1
          ? { field: pick.field, op: "eq", values: pick.values }
          : { field: pick.field, op: "in", values: pick.values },
      );
    }
  }
  return added.length === 0 ? dashboardFilters : [...dashboardFilters, ...added];
}

/** A sentence for what is picked, such as "region is North or South; month is 2026-01". */
export function describeSelections(selections: Selections, titleOf: (visual: string) => string): string[] {
  return Object.entries(selections).map(([visual, picks]) => {
    const parts = picks.map((p) => `${p.field} is ${p.values.map(String).join(" or ")}`);
    return `${titleOf(visual)}: ${parts.join(", ")}`;
  });
}

/**
 * `spec` with the marks the chart picked drawn at full strength and the rest faded, so the chart
 * that was clicked shows what is selected. Charts without an encoding block (tables, layered
 * specs) are returned unchanged.
 */
export function highlightSpec(spec: Record<string, unknown>, picks: Pick[] | undefined): Record<string, unknown> {
  const encoding = spec.encoding as Record<string, unknown> | undefined;
  if (!picks || picks.length === 0 || !encoding || typeof encoding !== "object") return spec;
  const test = picks
    .map((p) => `(${p.values.map((v) => `datum[${JSON.stringify(p.field)}] === ${JSON.stringify(v)}`).join(" || ")})`)
    .join(" && ");
  return { ...spec, encoding: { ...encoding, opacity: { condition: { test, value: 1 }, value: 0.3 } } };
}
