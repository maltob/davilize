import { useEffect, useRef, useState, type DragEvent, type SetStateAction } from "react";
import type { ChartType, ColumnView, Parameter, Visual } from "../types";
import {
  AGGREGATES,
  CHART_TYPES,
  aggregatesFor,
  defaultAgg,
  describeFilter,
  pillLabel,
  emptyChartHint,
  SLOTS,
  limitDraft,
  limitFromDraft,
  outputNames,
  paramType,
  type LimitDraft,
  type Pill,
  type PillAgg,
  type Slot,
  type Slots,
} from "../model";
import { FIELD_MIME, type FieldTarget } from "./DataPanel";
import { FilterRow } from "./FilterEditor";
import { PopoverButton } from "./Menu";
import { ChartIcon, Icon } from "./icons";


/** Controls are at least 24px tall and text is at least 12px. */
const control =
  "min-h-6 rounded-md border border-border bg-surface px-2 py-0.5 text-sm text-text focus-visible:outline-2 focus-visible:outline-accent";

/** What each chart type needs on its shelves. Shown under the chart-type picker. */
export const CHART_HINTS: Record<ChartType, string> = {
  bar: "Bar: one category on Columns, one measure on Rows. Color adds a series.",
  line: "Line: one date or ordered dimension on Columns, one measure on Rows. Color adds a series.",
  scatter: "Scatter: one measure on Columns and one on Rows. Color and Size are optional.",
  table: "Table: each field on Columns or Rows becomes a column, with one row per result.",
  heatmap: "Heatmap: a dimension on Columns, another on Rows, and a measure on Color.",
};

/** Whether a field may be dropped on a shelf, and what the drop zone says about it. */
interface DropCheck {
  valid: boolean;
  message: string;
}

function slotCheck(chart: ChartType, slot: Slot, label: string): DropCheck {
  if (slot === "size" && chart !== "scatter") {
    return { valid: false, message: "Size is used by Scatter charts only. Choose Scatter to use it." };
  }
  return { valid: true, message: `Drop to place on ${label}.` };
}

function readDrop(event: DragEvent): ColumnView | null {
  const raw = event.dataTransfer.getData(FIELD_MIME);
  if (!raw) return null;
  try {
    return JSON.parse(raw) as ColumnView;
  } catch {
    return null;
  }
}

/** Drop-target behaviour shared by the slots and the filter shelf. Invalid drops are refused. */
function dropProps(
  check: DropCheck,
  onDrop: (column: ColumnView, from: Slot | null) => void,
  setDrag: (update: SetStateAction<DropCheck | null>) => void,
) {
  return {
    onDragOver: (event: DragEvent) => {
      if (!event.dataTransfer.types.includes(FIELD_MIME)) return;
      if (check.valid) {
        event.preventDefault();
        event.dataTransfer.dropEffect = "copy";
      } else {
        event.dataTransfer.dropEffect = "none";
      }
      setDrag((prev) => (prev && prev.valid === check.valid && prev.message === check.message ? prev : check));
    },
    onDragLeave: () => setDrag(null),
    onDrop: (event: DragEvent) => {
      event.preventDefault();
      setDrag(null);
      if (!check.valid) return;
      const column = readDrop(event);
      const from = event.dataTransfer.getData(SLOT_MIME) as Slot | "";
      if (column) onDrop(column, from || null);
    },
  };
}

function dropClass(drag: DropCheck | null): string {
  if (!drag) return "border-transparent bg-surface-2";
  return drag.valid ? "border-accent bg-accent/10" : "border-danger bg-danger-bg";
}

/** Set when a field is dragged out of a shelf, so dropping it on another shelf moves it. */
const SLOT_MIME = "application/x-davilize-slot";

interface ShelfProps {
  visual: Visual;
  slots: Slots;
  columns: ColumnView[];
  onSlotMove: (from: Slot, to: Slot) => void;
  onSlot: (slot: Slot, pill: Pill | null) => void;
  onFieldDrop: (column: ColumnView, target: FieldTarget) => void;
}

/** The shelves for the given slots, in the order the slots are defined. */
function SlotShelves({ keys, visual, slots, columns, onSlot, onSlotMove, onFieldDrop }: ShelfProps & { keys: Slot[] }) {
  const emptyHint = emptyChartHint(visual.chart, slots);
  return (
    <>
      {SLOTS.filter((slot) => keys.includes(slot.key)).map((slot) => (
        <ShelfSlot
          key={slot.key}
          id={`shelf-${slot.key}`}
          label={slot.label}
          hint={slot.hint}
          pill={slots[slot.key]}
          column={columns.find((c) => c.name === slots[slot.key]?.field)}
          check={slotCheck(visual.chart, slot.key, slot.label)}
          describedBy={emptyHint ? "shelves-empty-hint" : undefined}
          slotKey={slot.key}
          onDrop={(column, from) => (from ? onSlotMove(from, slot.key) : onFieldDrop(column, slot.key))}
          onChange={(pill) => onSlot(slot.key, pill)}
        />
      ))}
    </>
  );
}

/** Columns, Rows and Filters as full-width strips above the chart, the way Tableau lays them out. */
export function AxisShelves(
  props: ShelfProps & {
    parameters: Parameter[];
    onChange: (patch: Partial<Visual>) => void;
    onNewParameter: (param: Parameter) => void;
  },
) {
  return (
    <div className="flex flex-col gap-1">
      <SlotShelves keys={["x", "y"]} {...props} />
      <FiltersShelf
        visual={props.visual}
        columns={props.columns}
        parameters={props.parameters}
        onChange={props.onChange}
        onDrop={(column) => props.onFieldDrop(column, "filter")}
        onNewParameter={props.onNewParameter}
      />
    </div>
  );
}

/** Why the chart is empty, in the shelves' own words. Each shelf points at it with aria-describedby. */
export function ShelvesHint({ visual, slots }: { visual: Visual; slots: Slots }) {
  const emptyHint = emptyChartHint(visual.chart, slots);
  if (!emptyHint) return null;
  return (
    <p id="shelves-empty-hint" role="status" className="rounded-md bg-surface-2 px-2 py-1 text-sm text-text">
      {emptyHint}
    </p>
  );
}

/** Chart type, Color, Size, sort and row limit: everything that shapes the marks, for the cards column. */
export function MarksCard({
  visual,
  slots,
  columns,
  parameters,
  onSlot,
  onSlotMove,
  onFieldDrop,
  onChange,
}: ShelfProps & { parameters: Parameter[]; onChange: (patch: Partial<Visual>) => void }) {
  // The hint says what the chart type needs; it is only worth showing while the chart is incomplete.
  const incomplete = emptyChartHint(visual.chart, slots) !== null;
  // Only the marks this chart type can use: no Size outside Scatter, no Color on a table.
  const markKeys: Slot[] = visual.chart === "scatter" ? ["color", "size"] : visual.chart === "table" ? [] : ["color"];
  const sorted = visual.sort !== null && visual.sort !== undefined;
  const limited = visual.limit !== null && visual.limit !== undefined;
  return (
    <div className="flex flex-col gap-4">
      <fieldset className="flex flex-col gap-1.5">
        <legend className="mb-1.5 text-xs font-medium text-muted">Chart type</legend>
        <div
          role="radiogroup"
          aria-label="Chart type"
          aria-describedby={incomplete ? "chart-type-hint" : undefined}
          className="grid grid-cols-5 gap-1"
        >
          {CHART_TYPES.map((chart) => {
            const checked = visual.chart === chart.value;
            return (
              <label
                key={chart.value}
                title={CHART_HINTS[chart.value as ChartType]}
                className={`flex min-h-12 cursor-pointer flex-col items-center justify-center gap-0.5 rounded-md border text-center text-2xs font-medium focus-within:outline-2 focus-within:outline-accent ${
                  checked ? "border-accent bg-accent/10 text-accent" : "border-transparent text-muted hover:bg-surface-2 hover:text-text"
                }`}
              >
                <input
                  type="radio"
                  name="chart-type"
                  value={chart.value}
                  checked={checked}
                  onChange={() => onChange({ chart: chart.value as ChartType })}
                  className="sr-only"
                />
                <ChartIcon chart={chart.value as ChartType} />
                {chart.label}
              </label>
            );
          })}
        </div>
        {incomplete && (
          <p id="chart-type-hint" className="text-xs text-muted">
            {CHART_HINTS[visual.chart]}
          </p>
        )}
      </fieldset>

      {markKeys.length > 0 && (
      <div className="flex flex-col gap-1">
        <h3 className="text-xs font-medium text-muted">Marks</h3>
        <SlotShelves
          keys={markKeys}
          visual={visual}
          slots={slots}
          columns={columns}
          onSlot={onSlot}
          onSlotMove={onSlotMove}
          onFieldDrop={onFieldDrop}
        />
      </div>
      )}

      <details open={sorted || limited} className="group border-t border-border pt-3">
        <summary className="flex cursor-pointer list-none items-center gap-1.5 text-xs font-medium text-muted hover:text-text [&::-webkit-details-marker]:hidden">
          <Icon name="chevronDown" size={13} className="-rotate-90 transition-transform group-open:rotate-0" />
          Sort and limit
          {(sorted || limited) && <span className="font-normal">(set)</span>}
        </summary>
      <div className="mt-2 grid grid-cols-2 gap-2">
        <label className="flex flex-col gap-1 text-xs font-medium text-muted">
          Sort by
          <select
            className={`${control} normal-case tracking-normal`}
            value={visual.sort?.by ?? ""}
            onChange={(event) => {
              const by = event.target.value;
              onChange({ sort: by ? { by, direction: visual.sort?.direction ?? "desc" } : null });
            }}
          >
            <option value="">None</option>
            {outputNames(visual).map((name) => (
              <option key={name} value={name}>
                {name}
              </option>
            ))}
          </select>
        </label>
        <label className="flex flex-col gap-1 text-xs font-medium text-muted">
          Direction
          <select
            className={`${control} normal-case tracking-normal`}
            value={visual.sort?.direction ?? "desc"}
            disabled={!visual.sort}
            onChange={(event) =>
              visual.sort && onChange({ sort: { by: visual.sort.by, direction: event.target.value as "asc" | "desc" } })
            }
          >
            <option value="desc">Descending</option>
            <option value="asc">Ascending</option>
          </select>
        </label>
        <LimitField limit={visual.limit} parameters={parameters} onChange={(limit) => onChange({ limit })} />
      </div>
      </details>
    </div>
  );
}

/**
 * One shelf. Its hint and drop explanation are real text, linked to the section with
 * aria-describedby. While a field is dragged over it the zone shows whether it is valid.
 */
function ShelfSlot({
  id,
  label,
  hint,
  pill,
  column,
  slotKey,
  check,
  describedBy,
  onDrop,
  onChange,
}: {
  id: string;
  label: string;
  hint: string;
  pill: Pill | null;
  column?: ColumnView;
  slotKey: Slot;
  check: DropCheck;
  describedBy?: string;
  onDrop: (column: ColumnView, from: Slot | null) => void;
  onChange: (pill: Pill | null) => void;
}) {
  const [drag, setDrag] = useState<DropCheck | null>(null);
  const hintId = `${id}-hint`;
  const bodyId = `${id}-body`;
  const showBody = drag !== null || pill === null;
  const described = [hintId, showBody ? bodyId : null, describedBy ?? null].filter(Boolean).join(" ");
  return (
    <section
      aria-label={`${label} shelf`}
      aria-describedby={described}
      {...dropProps(check, onDrop, setDrag)}
      className={`flex min-h-9 flex-wrap items-center gap-x-2 gap-y-1 rounded-md border border-dashed px-2 py-1 ${dropClass(drag)}`}
    >
      <h3 className="w-14 shrink-0 text-xs font-medium text-muted">{label}</h3>
      <span id={hintId} className="sr-only">
        {hint}
      </span>
      {pill && <PillView label={label} pill={pill} column={column} slotKey={slotKey} onChange={onChange} />}
      {showBody && (
        <p id={bodyId} className={`text-xs ${drag && !drag.valid ? "font-medium text-danger" : "text-muted"}`}>
          {drag ? drag.message : "Drag a field here"}
        </p>
      )}
    </section>
  );
}

function PillView({
  label,
  pill,
  column,
  slotKey,
  onChange,
}: {
  label: string;
  pill: Pill;
  column?: ColumnView;
  slotKey: Slot;
  onChange: (pill: Pill | null) => void;
}) {
  const id = `${label.replace(/\s+/g, "-").toLowerCase()}-${pill.field}`.replace(/[^A-Za-z0-9_-]/g, "_");
  // Only aggregates that work for the field type (no Sum of text). A saved report may already use another one; keep it listed.
  const allowedAggs = aggregatesFor(column?.family);
  if (!allowedAggs.includes(pill.agg)) allowedAggs.push(pill.agg);
  const tone = pill.kind === "measure" ? "bg-measure-bg text-measure" : "bg-dim-bg text-dim";
  return (
    <div className={`inline-flex min-w-0 max-w-full items-center rounded-md ${tone}`}>
      <span
        draggable
        aria-hidden="true"
        title="Drag to another shelf"
        onDragStart={(event) => {
          const field: ColumnView = column ?? { name: pill.field, data_type: "", family: "other", role: "dimension" };
          event.dataTransfer.setData(FIELD_MIME, JSON.stringify(field));
          event.dataTransfer.setData(SLOT_MIME, slotKey);
          event.dataTransfer.effectAllowed = "copyMove";
        }}
        className="flex shrink-0 cursor-grab select-none items-center self-stretch pl-1 opacity-60"
      >
        <Icon name="grip" size={14} />
      </span>
      <PopoverButton
        dialogLabel={`${pill.field} on ${label}`}
        ariaLabel={`Edit ${pill.field} on ${label}`}
        title={`${pillLabel(pill)}: click to change`}
        className="inline-flex min-h-7 min-w-0 items-center gap-1 px-1 text-sm font-medium focus-visible:outline-2 focus-visible:outline-accent"
        trigger={
          <>
            <span className="truncate">{pillLabel(pill)}</span>
            <Icon name="chevronDown" size={12} className="opacity-60" />
          </>
        }
      >
        {() => (
          <div className="flex flex-col gap-3">
            <label className="flex flex-col gap-1 text-xs font-medium text-muted">
              Use as
              <select
                id={`${id}-kind`}
                aria-label={`Field kind for ${pill.field} on ${label}`}
                className={control}
                value={pill.kind}
                onChange={(event) => {
                  const kind = event.target.value as Pill["kind"];
                  onChange({ field: pill.field, kind, agg: kind === "measure" ? (column ? defaultAgg(column) : "sum") : pill.agg });
                }}
              >
                <option value="dimension">Dimension (group by it)</option>
                <option value="measure">Measure (total it)</option>
              </select>
            </label>
            {pill.kind === "measure" && (
              <label className="flex flex-col gap-1 text-xs font-medium text-muted">
                Aggregate
                <select
                  id={`${id}-agg`}
                  aria-label={`Aggregation for ${pill.field} on ${label}`}
                  className={control}
                  value={pill.agg}
                  onChange={(event) => onChange({ ...pill, agg: event.target.value as PillAgg })}
                >
                  {AGGREGATES.filter((agg) => allowedAggs.includes(agg.value)).map((agg) => (
                    <option key={agg.value} value={agg.value}>
                      {agg.label}
                    </option>
                  ))}
                </select>
              </label>
            )}
          </div>
        )}
      </PopoverButton>
      <button
        type="button"
        onClick={() => onChange(null)}
        aria-label={`Remove ${pill.field} from ${label}`}
        title="Remove"
        className="flex h-7 w-6 shrink-0 items-center justify-center rounded-r-md opacity-60 hover:opacity-100 focus-visible:outline-2 focus-visible:outline-accent"
      >
        <Icon name="x" size={13} />
      </button>
    </div>
  );
}

function FiltersShelf({
  visual,
  columns,
  parameters,
  onChange,
  onDrop,
  onNewParameter,
}: {
  visual: Visual;
  columns: ColumnView[];
  parameters: Parameter[];
  onChange: (patch: Partial<Visual>) => void;
  onDrop: (column: ColumnView) => void;
  onNewParameter: (param: Parameter) => void;
}) {
  const [drag, setDrag] = useState<DropCheck | null>(null);
  const valid: DropCheck = { valid: true, message: "Drop to filter on this field." };
  const filters = visual.filters;
  // A filter that was just added (by a drop or by the button) opens its editor straight away.
  const [opened, setOpened] = useState<number | null>(null);
  const count = useRef(filters.length);
  useEffect(() => {
    if (filters.length > count.current) setOpened(filters.length - 1);
    count.current = filters.length;
  }, [filters.length]);
  const write = (next: Visual["filters"]) => onChange({ filters: next });
  const first = columns[0];
  return (
    <section
      aria-label="Filters shelf"
      aria-describedby="filters-shelf-hint"
      {...dropProps(valid, onDrop, setDrag)}
      className={`flex min-h-9 flex-wrap items-center gap-x-2 gap-y-1 rounded-md border border-dashed px-2 py-1 ${dropClass(drag)}`}
    >
      <h3 className="w-14 shrink-0 text-xs font-medium text-muted">Filters</h3>
      <p id="filters-shelf-hint" className="sr-only">
        Filters keep rows that match. After totals filters apply to measure totals.
      </p>
      {filters.map((filter, index) => (
        <PopoverButton
          key={`${index}-${opened === index}`}
          initialOpen={opened === index}
          dialogLabel={`Filter on ${filter.field}`}
          ariaLabel={`Edit filter: ${describeFilter(filter)}`}
          className="inline-flex min-h-7 max-w-72 items-center gap-1 rounded-md border border-border bg-surface px-2 text-sm text-text hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-accent"
          trigger={
            <>
              <Icon name="filter" size={13} className="text-muted" />
              <span className="truncate">{describeFilter(filter)}</span>
            </>
          }
        >
          {(close) => (
            <>
              <FilterRow
                index={index}
                filter={filter}
                visual={visual}
                columns={columns}
                parameters={parameters}
                onNewParameter={onNewParameter}
                onChange={(next) => write(filters.map((f, i) => (i === index ? next : f)))}
                onRemove={() => {
                  close();
                  write(filters.filter((_, i) => i !== index));
                }}
              />
              <button type="button" onClick={close} className={`${control} self-end font-medium`}>
                Done
              </button>
            </>
          )}
        </PopoverButton>
      ))}
      {drag ? (
        <p className="text-xs text-muted">{drag.message}</p>
      ) : (
        <button
          type="button"
          onClick={() => first && write([...filters, { field: first.name, op: "is_not_null", values: [] }])}
          disabled={!first}
          className="inline-flex min-h-7 items-center gap-1 rounded-md px-1.5 text-xs text-muted hover:bg-surface hover:text-text disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-accent"
        >
          <Icon name="plus" size={13} />
          Add filter
        </button>
      )}
    </section>
  );
}

/**
 * Row limit: no limit, a number, or a whole-number parameter. The number stays
 * selected while the box is empty (an empty box means no limit).
 */
function LimitField({
  limit,
  parameters,
  onChange,
}: {
  limit: Visual["limit"];
  parameters: Parameter[];
  onChange: (limit: Visual["limit"]) => void;
}) {
  const draft: LimitDraft = limitDraft(limit);
  const [numberMode, setNumberMode] = useState(draft.kind === "number");
  useEffect(() => {
    if (draft.kind !== "none") setNumberMode(draft.kind === "number");
  }, [draft.kind]);

  const integerParams = parameters.filter((p) => paramType(p) === "integer");
  const sourceValue = draft.kind === "param" ? `param:${draft.name}` : numberMode ? "number" : "none";
  const referenced = draft.kind === "param" && !integerParams.some((p) => p.name === draft.name);

  return (
    <div role="group" aria-labelledby="row-limit-label" className="col-span-2 flex flex-col gap-1">
      <span id="row-limit-label" className="text-xs font-medium text-muted">
        Row limit
      </span>
      <div className="flex flex-wrap items-center gap-2">
        <label className="sr-only" htmlFor="row-limit-source">
          Row limit source
        </label>
        <select
          id="row-limit-source"
          className={`${control} normal-case tracking-normal`}
          value={sourceValue}
          onChange={(e) => {
            const value = e.target.value;
            if (value === "none") {
              setNumberMode(false);
              onChange(null);
            } else if (value === "number") {
              setNumberMode(true);
              onChange(limitFromDraft({ kind: "number", text: draft.kind === "number" ? draft.text : "" }));
            } else {
              setNumberMode(false);
              onChange({ param: value.slice("param:".length) });
            }
          }}
        >
          <option value="none">No limit</option>
          <option value="number">Number of rows</option>
          {integerParams.map((p) => (
            <option key={p.name} value={`param:${p.name}`}>
              Parameter: {p.name}
            </option>
          ))}
          {referenced && draft.kind === "param" && (
            <option value={sourceValue}>Parameter: {draft.name} (not a whole number)</option>
          )}
        </select>
        {sourceValue === "number" && (
          <input
            type="number"
            min={1}
            aria-label="Row limit"
            placeholder="Rows"
            className={`${control} normal-case tracking-normal w-28`}
            value={draft.kind === "number" ? draft.text : ""}
            onChange={(event) => onChange(limitFromDraft({ kind: "number", text: event.target.value }))}
          />
        )}
      </div>
    </div>
  );
}
