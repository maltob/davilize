import { useState } from "react";
import type { CalculatedField, ChartType, ColumnView, Dataset, Parameter, Report, Source } from "../types";
import { SLOTS, describeJoin, slotInfo, type Slot } from "../model";
import { CalculatedFieldsSection } from "./CalculatedFields";
import { JoinsSection } from "./Joins";
import { ParametersSection } from "./Parameters";
import { Icon, SectionToggle, TypeBadge } from "./icons";
import { MenuButton } from "./Menu";

/** MIME type for field drags. The payload is the field's ColumnView as JSON. */
export const FIELD_MIME = "application/x-davilize-field";
export type FieldTarget = Slot | "filter";

interface Props {
  report: Report;
  /** The chart being built, which names its shelves ("Line" on a combo chart). */
  chart?: ChartType;
  reportPath: string | null;
  datasets: Dataset[];
  sources: Source[];
  schemas: Record<string, ColumnView[]>;
  active: string | null;
  busy: boolean;
  onSelect: (dataset: string) => void;
  onAddFiles: () => void;
  onAddWeb: () => void;
  /** Add → Database; left out where databases cannot be reached (the web version). */
  onAddDatabase?: () => void;
  /** Web only, where the browser can link a folder. */
  onAddFolder?: () => void;
  onAddField: (column: ColumnView, target: FieldTarget) => void;
  /** Each resolves to an error message, or null when the change was applied. */
  onSaveCalculated: (dataset: string, field: CalculatedField, original: string | null) => Promise<string | null>;
  onDeleteCalculated: (dataset: string, name: string) => Promise<string | null>;
  /** Each resolves to an error message, or null when the change was applied. */
  onSaveJoined: (dataset: Dataset, original: string | null) => Promise<string | null>;
  onDeleteJoined: (name: string) => Promise<string | null>;
  /** The joined dataset's form was closed without saving. */
  onCancelJoined: (name: string) => void;
  onSaveParameter: (param: Parameter, original: string | null) => void;
  onDeleteParameter: (name: string) => void;
}

const newButton =
  "inline-flex min-h-7 items-center gap-1 whitespace-nowrap rounded-md border border-border bg-surface px-2 text-xs font-medium text-text hover:bg-surface-2 disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-accent";

/** Where a dataset comes from, in a few words: its file name, or how it is joined. */
function sourceLabel(dataset: Dataset | undefined, sources: Source[]): string {
  if (!dataset) return "";
  if ((dataset.joins ?? []).length > 0) return describeJoin(dataset);
  const source = sources.find((s) => s.name === dataset.source);
  return source?.type === "file" ? source.path.split(/[\\/]/).pop() ?? source.path : dataset.source;
}

/**
 * The Fields pane: the dataset picker, a field search, and the dimensions and measures to drag
 * onto shelves. Calculated fields, joined datasets and parameters are made from the "Add" menu
 * and listed only once there are some.
 */
export function DataPanel({
  report,
  chart,
  reportPath,
  datasets,
  sources,
  schemas,
  active,
  busy,
  onSelect,
  onAddFiles,
  onAddWeb,
  onAddDatabase,
  onAddFolder,
  onAddField,
  onSaveCalculated,
  onDeleteCalculated,
  onSaveJoined,
  onDeleteJoined,
  onCancelJoined,
  onSaveParameter,
  onDeleteParameter,
}: Props) {
  const columns = active ? schemas[active] ?? [] : [];
  const [query, setQuery] = useState("");
  // Bumped by the "Add" menu; each section opens its form when its counter changes.
  const [requests, setRequests] = useState({ calc: 0, join: 0, param: 0 });
  const ask = (key: keyof typeof requests) => setRequests((r) => ({ ...r, [key]: r[key] + 1 }));
  const needle = query.trim().toLowerCase();
  const shown = needle ? columns.filter((c) => c.name.toLowerCase().includes(needle)) : columns;
  const dimensions = shown.filter((c) => c.role === "dimension");
  const measures = shown.filter((c) => c.role === "measure");
  const sourceText = sourceLabel(
    datasets.find((d) => d.name === active),
    sources,
  );

  return (
    <div className="flex h-full flex-col gap-4 overflow-y-auto p-3">
      <section aria-labelledby="sources-heading" className="flex flex-col gap-2">
        <div className="flex items-center gap-2">
          <h2 id="sources-heading" className="flex-1 text-sm font-semibold text-text">
            Data
          </h2>
          <MenuButton
            menuLabel="Add"
            className={newButton}
            disabled={busy}
            items={[
              { label: "Data files…", icon: "database", onSelect: onAddFiles },
              ...(onAddFolder ? [{ label: "Linked folder…", icon: "database" as const, onSelect: onAddFolder }] : []),
              { label: "Web data…", icon: "database", onSelect: onAddWeb },
              ...(onAddDatabase ? [{ label: "Database…", icon: "database" as const, onSelect: onAddDatabase }] : []),
              { label: "Calculated field", icon: "fx", onSelect: () => ask("calc"), disabled: !active, separator: true },
              { label: "Joined dataset", icon: "dashboard", onSelect: () => ask("join"), disabled: datasets.length === 0 },
              { label: "Parameter", icon: "at", onSelect: () => ask("param") },
            ]}
          >
            <Icon name="plus" size={14} />
            Add
          </MenuButton>
        </div>
        {datasets.length === 0 ? (
          <button type="button" onClick={onAddFiles} disabled={busy} className={`${newButton} justify-center`}>
            Add data files
          </button>
        ) : (
          <div className="flex flex-col gap-0.5">
            <label htmlFor="dataset-picker" className="sr-only">
              Dataset
            </label>
            <select
              id="dataset-picker"
              value={active ?? ""}
              onChange={(e) => onSelect(e.target.value)}
              className="min-h-8 w-full rounded-md border border-border bg-surface px-2 text-sm font-medium text-text focus-visible:outline-2 focus-visible:outline-accent"
            >
              {active === null && <option value="">Choose a dataset</option>}
              {datasets.map((d) => (
                <option key={d.name} value={d.name}>
                  {d.name}
                  {(d.joins ?? []).length > 0 ? " (joined)" : ""}
                </option>
              ))}
            </select>
            {sourceText && (
              <span className="truncate px-1 text-2xs text-muted" title={sourceText}>
                {sourceText}
              </span>
            )}
          </div>
        )}
      </section>

      {active && columns.length > 0 && (
        <div className="relative">
          <Icon name="search" size={14} className="pointer-events-none absolute left-2 top-1/2 -translate-y-1/2 text-muted" />
          <label htmlFor="field-search" className="sr-only">
            Search fields
          </label>
          <input
            id="field-search"
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search fields"
            className="min-h-8 w-full rounded-md border border-border bg-surface pl-7 pr-2 text-sm text-text placeholder:text-muted focus-visible:outline-2 focus-visible:outline-accent"
          />
        </div>
      )}

      {active && (
        <>
          <FieldGroup title="Dimensions" columns={dimensions} filtered={needle !== ""} chart={chart} onAddField={onAddField} />
          <FieldGroup title="Measures" columns={measures} filtered={needle !== ""} chart={chart} onAddField={onAddField} />
          <CalculatedFieldsSection
            report={report}
            reportPath={reportPath}
            dataset={active}
            columns={columns}
            newRequest={requests.calc}
            onSave={(field, original) => onSaveCalculated(active, field, original)}
            onDelete={(name) => onDeleteCalculated(active, name)}
          />
        </>
      )}
      <JoinsSection
        report={report}
        schemas={schemas}
        newRequest={requests.join}
        onSave={onSaveJoined}
        onDelete={onDeleteJoined}
        onCancelEdit={onCancelJoined}
      />
      <ParametersSection report={report} newRequest={requests.param} onSave={onSaveParameter} onDelete={onDeleteParameter} />
    </div>
  );
}

function FieldGroup({
  title,
  columns,
  filtered,
  chart,
  onAddField,
}: {
  title: string;
  columns: ColumnView[];
  filtered: boolean;
  chart?: ChartType;
  onAddField: (column: ColumnView, target: FieldTarget) => void;
}) {
  const [open, setOpen] = useState(true);
  const panelId = `fields-${title.toLowerCase()}`;
  if (columns.length === 0 && !filtered) return null;
  return (
    <section aria-label={title} className="flex flex-col gap-1">
      <div className="flex items-center">
        <SectionToggle
          title={title}
          count={columns.length}
          open={open}
          controls={panelId}
          onToggle={() => setOpen((value) => !value)}
        />
      </div>
      <div id={panelId} hidden={!open}>
        {columns.length === 0 ? (
          <p className="px-2 text-xs text-muted">No matching fields</p>
        ) : (
          <ul className="flex flex-col">
            {columns.map((column) => (
              <li key={column.name} className="group flex items-center gap-2 rounded px-1 hover:bg-surface-2">
                <span
                  draggable
                  onDragStart={(event) => {
                    event.dataTransfer.setData(FIELD_MIME, JSON.stringify(column));
                    event.dataTransfer.effectAllowed = "copy";
                  }}
                  className="flex min-h-7 min-w-0 flex-1 cursor-grab items-center gap-2"
                  title={`${column.name} (${column.data_type})`}
                >
                  <TypeBadge family={column.family} role={column.role} />
                  <span className="truncate text-sm">{column.name}</span>
                  {column.calculated && (
                    <>
                      <Icon name="fx" size={13} className="text-muted" />
                      <span className="sr-only">(calculated field)</span>
                    </>
                  )}
                </span>
                <select
                  aria-label={`Add ${column.name} to a shelf`}
                  title={`Add ${column.name} to a shelf`}
                  value=""
                  onChange={(event) => {
                    const target = event.target.value as FieldTarget | "";
                    if (target) onAddField(column, target);
                  }}
                  className="h-6 w-6 shrink-0 cursor-pointer appearance-none rounded text-center text-base leading-none text-muted opacity-0 hover:bg-surface hover:text-text focus-visible:opacity-100 focus-visible:outline-2 focus-visible:outline-accent group-hover:opacity-100 [@media(hover:none)]:opacity-100"
                >
                  <option value="" disabled hidden>
                    +
                  </option>
                  <option value="" disabled>
                    Add to…
                  </option>
                  {SLOTS.map((slot) => (
                    <option key={slot.key} value={slot.key}>
                      {chart ? slotInfo(chart, slot.key).label : slot.label}
                    </option>
                  ))}
                  <option value="filter">Filters</option>
                </select>
              </li>
            ))}
          </ul>
        )}
      </div>
    </section>
  );
}
