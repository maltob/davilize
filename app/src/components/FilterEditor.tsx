import { useState } from "react";
import { ParameterForm } from "./Parameters";
import { ValueInput } from "./ValueInput";
import { ValuePicker } from "./ValuePicker";
import type { ColumnView, Filter, FilterOp, FilterScope, Parameter, Visual } from "../types";
import {
  FILTER_OPS,
  FILTER_SCOPES,
  filterFamily,
  filterFieldOptions,
  filterScope,
  newFilter,
  valueDraft,
  valueDrafts,
  valueFromDraft,
  withScope,
  type ValueDraft,
} from "../model";

/** Controls are at least 24px tall and text is at least 12px. */
const control =
  "min-h-6 rounded-md border border-border bg-surface px-2 py-0.5 text-sm text-text focus-visible:outline-2 focus-visible:outline-accent";

interface Props {
  /** Heading shown above the list, for example "Filters" or "Shared filters". */
  title: string;
  filters: Filter[];
  columns: ColumnView[];
  parameters: Parameter[];
  /**
   * The visual the filters belong to: totals can then be filtered too. Omit it for
   * shared dashboard filters, which are row filters only.
   */
  visual?: Visual;
  /** The dataset whose values are offered for a field, when the filters have no visual. */
  datasetFor?: (field: string) => string | undefined;
  onChange: (filters: Filter[]) => void;
}

/** A list of filters with add and remove, used by the chart builder and by dashboards. */
export function FilterEditor({ title, filters, columns, parameters, visual, datasetFor, onChange }: Props) {
  const replace = (index: number, next: Filter) => onChange(filters.map((f, i) => (i === index ? next : f)));
  const first = columns[0];

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center justify-between gap-2">
        <h3 className="text-sm font-semibold text-text">{title}</h3>
        <button
          type="button"
          onClick={() => first && onChange([...filters, newFilter(first)])}
          disabled={!first}
          className="min-h-6 rounded-md border border-border px-2 py-0.5 text-xs hover:bg-surface-2 disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-accent"
        >
          Add filter
        </button>
      </div>
      {filters.length === 0 && <p className="text-xs text-muted">Drag a field here or choose Add filter.</p>}
      {filters.map((filter, index) => (
        <FilterRow
          key={index}
          index={index}
          filter={filter}
          visual={visual}
          dataset={visual?.dataset ?? datasetFor?.(filter.field)}
          columns={columns}
          parameters={parameters}
          onChange={(next) => replace(index, next)}
          onRemove={() => onChange(filters.filter((_, i) => i !== index))}
        />
      ))}
    </div>
  );
}

/** One filter: its scope, field, condition and values. */
export function FilterRow({
  index,
  filter,
  visual,
  dataset,
  columns,
  parameters,
  onChange,
  onRemove,
  onNewParameter,
}: {
  index: number;
  filter: Filter;
  visual: Visual | undefined;
  /** Where the field's values are read from, to offer them. */
  dataset: string | undefined;
  columns: ColumnView[];
  parameters: Parameter[];
  onChange: (next: Filter) => void;
  onRemove: () => void;
  /** Declares a parameter made from a value's "New parameter…" choice. Without it that choice is not offered. */
  onNewParameter?: (param: Parameter) => void;
}) {
  const scope = filterScope(filter);
  const options = filterFieldOptions(scope, visual, columns);
  // A field that is not offered here (for example from a hand-written file) stays visible.
  const fieldChoices = options.includes(filter.field) ? options : [filter.field, ...options];
  const family = filterFamily(filter, visual, columns);
  const slots = FILTER_OPS.find((o) => o.value === filter.op)?.slots ?? "list";
  const drafts = valueDrafts(filter);
  // Conditions met by whole values; for a range or words to find, a list of them is no help.
  const offered = scope === "row" && (filter.op === "eq" || filter.op === "ne" || filter.op === "in");
  const picking = offered && filter.op === "in" && dataset !== undefined;
  const writeValues = (next: ValueDraft[]) => onChange({ ...filter, values: next.map((d) => valueFromDraft(d, family)) });

  const changeScope = (next: FilterScope) => {
    const nextOptions = filterFieldOptions(next, visual, columns);
    const field = nextOptions.includes(filter.field) ? filter.field : (nextOptions[0] ?? filter.field);
    onChange({ ...withScope(filter, next), field });
  };

  const changeOp = (op: FilterOp) => {
    const nextSlots = FILTER_OPS.find((o) => o.value === op)?.slots ?? "list";
    const keep = nextSlots === "none" ? 0 : nextSlots === "one" ? 1 : nextSlots === "two" ? 2 : undefined;
    const values = filter.values.map(valueDraft).slice(0, keep);
    onChange({ ...filter, op, values: values.map((d) => valueFromDraft(d, family)) });
  };

  return (
    <div className="flex flex-col gap-2 rounded-md bg-surface-2 p-2">
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <label className="sr-only" htmlFor={`filter-field-${index}`}>
          Filter field
        </label>
        <select
          id={`filter-field-${index}`}
          className={`${control} w-full min-w-0 py-0.5`}
          value={filter.field}
          onChange={(e) => onChange({ ...filter, field: e.target.value })}
        >
          {fieldChoices.map((name) => (
            <option key={name} value={name}>
              {name}
            </option>
          ))}
        </select>
        {visual ? (
          <>
            <label className="sr-only" htmlFor={`filter-scope-${index}`}>
              Filter {index + 1} applies to
            </label>
            <select
              id={`filter-scope-${index}`}
              className={`${control} py-0.5`}
              value={scope}
              onChange={(e) => changeScope(e.target.value as FilterScope)}
            >
              {FILTER_SCOPES.map((s) => (
                <option key={s.value} value={s.value}>
                  {s.label}
                </option>
              ))}
            </select>
          </>
        ) : (
          <span className="text-xs text-muted">Each row</span>
        )}
        <label className="sr-only" htmlFor={`filter-op-${index}`}>
          Filter condition
        </label>
        <select
          id={`filter-op-${index}`}
          className={`${control} py-0.5`}
          value={filter.op}
          onChange={(e) => changeOp(e.target.value as FilterOp)}
        >
          {FILTER_OPS.filter((o) => scope === "row" || o.value !== "matches").map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </select>
        {scope === "aggregate" && options.length === 0 && (
          <span className="text-xs text-muted">Add a measure to filter totals.</span>
        )}
        {!visual && scope === "aggregate" && (
          <span role="alert" className="text-xs text-danger">
            Dashboards filter rows only. Remove this filter.
          </span>
        )}
        <button
          type="button"
          onClick={onRemove}
          aria-label={`Remove filter on ${filter.field}`}
          className="ml-auto min-h-6 rounded px-2 py-0.5 text-sm text-muted hover:bg-surface hover:text-text focus-visible:outline-2 focus-visible:outline-accent"
        >
          Remove
        </button>
      </div>

      {picking && (
        <ValuePicker
          // A search for one field's values means nothing for another's.
          key={filter.field}
          id={`filter-${index}-values`}
          field={filter.field}
          dataset={dataset}
          family={family}
          values={filter.values}
          parameters={parameters}
          onNewParameter={onNewParameter}
          onChange={(values) => onChange({ ...filter, values })}
        />
      )}
      {slots !== "none" &&
        !picking &&
        drafts.map((draft, i) => (
          <ValueRow
            key={i}
            id={`filter-${index}-value-${i}`}
            label={slots === "two" ? (i === 0 ? "Lower" : "Upper") : slots === "list" ? `Value ${i + 1}` : "Value"}
            draft={draft}
            parameters={parameters}
            numeric={family === "number"}
            field={filter.field}
            dataset={offered ? dataset : undefined}
            onNewParameter={onNewParameter}
            onChange={(next) => writeValues(drafts.map((d, j) => (j === i ? next : d)))}
            onRemove={slots === "list" && drafts.length > 1 ? () => writeValues(drafts.filter((_, j) => j !== i)) : undefined}
          />
        ))}
      {slots === "list" && !picking && (
        <button
          type="button"
          onClick={() => writeValues([...drafts, { kind: "text", text: "" }])}
          className="min-h-6 self-start rounded-md border border-border px-2 py-0.5 text-xs hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent"
        >
          Add value
        </button>
      )}
    </div>
  );
}

/** One value of a filter: typed text, empty (NULL), or a declared parameter. */
function ValueRow({
  id,
  label,
  draft,
  parameters,
  numeric,
  field,
  dataset,
  onChange,
  onRemove,
  onNewParameter,
}: {
  id: string;
  label: string;
  draft: ValueDraft;
  parameters: Parameter[];
  numeric: boolean;
  field: string;
  dataset: string | undefined;
  onChange: (next: ValueDraft) => void;
  onRemove?: () => void;
  onNewParameter?: (param: Parameter) => void;
}) {
  const [creating, setCreating] = useState(false);
  const sourceValue = draft.kind === "param" ? `param:${draft.name}` : draft.kind === "null" ? "null" : "text";
  const declared = draft.kind === "param" && parameters.some((p) => p.name === draft.name);

  return (
    <div className="flex flex-wrap items-center gap-2">
      <label htmlFor={`${id}-source`} className="text-xs text-muted">
        {label}
      </label>
      <select
        id={`${id}-source`}
        className={`${control} py-0.5`}
        value={sourceValue}
        onChange={(e) => {
          const value = e.target.value;
          if (value === "new") setCreating(true);
          else if (value === "text") onChange({ kind: "text", text: "" });
          else if (value === "null") onChange({ kind: "null" });
          else onChange({ kind: "param", name: value.slice("param:".length) });
        }}
      >
        <option value="text">Typed value</option>
        <option value="null">Empty</option>
        {parameters.map((p) => (
          <option key={p.name} value={`param:${p.name}`}>
            Parameter: {p.name}
          </option>
        ))}
        {draft.kind === "param" && !declared && (
          <option value={sourceValue}>Parameter: {draft.name} (not declared)</option>
        )}
        {onNewParameter && <option value="new">New parameter…</option>}
      </select>
      {draft.kind === "text" && (
        <ValueInput
          id={id}
          label={label}
          numeric={numeric}
          value={draft.text}
          dataset={dataset}
          field={field}
          onCommit={(text) => onChange({ kind: "text", text })}
          className={`${control} min-w-40 flex-1 py-0.5`}
        />
      )}
      {onRemove && (
        <button
          type="button"
          onClick={onRemove}
          aria-label={`Remove ${label.toLowerCase()}`}
          className="min-h-6 rounded px-2 py-0.5 text-xs text-muted hover:bg-surface hover:text-text focus-visible:outline-2 focus-visible:outline-accent"
        >
          Remove value
        </button>
      )}
      {creating && onNewParameter && (
        <div className="w-full">
          <ParameterForm
            initial={null}
            takenNames={parameters.map((p) => p.name)}
            usedBy={[]}
            onSave={(param) => {
              onNewParameter(param);
              onChange({ kind: "param", name: param.name });
              setCreating(false);
            }}
            onCancel={() => setCreating(false)}
          />
        </div>
      )}
    </div>
  );
}
