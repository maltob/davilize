import { useEffect, useId, useRef, useState } from "react";
import { OFFERED, useColumnValues } from "./ValueInput";
import { valueFromDraft, valueText } from "../model";
import type { Family, Parameter } from "../types";
import { ParameterForm } from "./Parameters";
import { Icon } from "./icons";

const focus = "focus-visible:outline-2 focus-visible:outline-accent";

/**
 * The values of an "is one of" filter: those chosen, each with a button to remove it, above a
 * searchable list of the column's own values to tick. Text the list does not have can be added
 * as it is typed. A change applies at once, and the list stays open for the next.
 */
export function ValuePicker({
  id,
  field,
  dataset,
  family,
  values,
  parameters,
  onChange,
  onNewParameter,
}: {
  id: string;
  field: string;
  dataset: string;
  family: Family | undefined;
  values: unknown[];
  parameters: Parameter[];
  onChange: (values: unknown[]) => void;
  /** Declares a parameter made here. Without it that choice is not offered. */
  onNewParameter?: (param: Parameter) => void;
}) {
  const [text, setText] = useState("");
  const [creating, setCreating] = useState(false);
  const [active, setActive] = useState(-1);
  const listId = useId();
  const searchRef = useRef<HTMLInputElement>(null);
  const search = text.trim();
  const { offers, loadedFor } = useColumnValues(dataset, field, search, true);
  // Enter pressed before the list caught up with the typing: applied when it has.
  const enterPending = useRef(false);

  // "10" and the "10.0" a decimal column reports are the same value.
  const read = (value: string) => valueFromDraft({ kind: "text", text: value }, family);
  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
  const isChosen = (value: string) => values.some((v) => same(v, read(value)));
  const toggle = (value: string) => {
    const next = read(value);
    onChange(isChosen(value) ? values.filter((v) => !same(v, next)) : [...values, next]);
  };

  const listed = offers ?? [];
  const addable =
    search !== "" &&
    (family !== "number" || Number.isFinite(Number(search))) &&
    !listed.some((o) => same(read(o.value), read(search)));
  const entries = [...listed.map((o) => o.value), ...(addable ? [search] : [])];
  const unusedParameters = parameters.filter((p) => !values.some((v) => same(v, { param: p.name })));

  const choose = () => {
    const value = entries[active] ?? (search ? entries[0] : undefined);
    if (value === undefined) return;
    toggle(value);
    setText("");
    setActive(-1);
  };
  useEffect(() => {
    setActive(-1);
    if (enterPending.current && loadedFor === search) {
      enterPending.current = false;
      choose();
    }
    // Only when a new list arrives.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [offers]);

  return (
    <div className="flex min-w-0 flex-col gap-2">
      {values.length > 0 && (
        <div className="flex items-start gap-2">
          <ul aria-label="Chosen values" className="flex max-h-32 min-w-0 flex-1 flex-wrap gap-1 overflow-y-auto">
            {values.map((value, i) => (
              <li
                key={i}
                className="inline-flex min-w-0 max-w-full items-center rounded-md border border-border bg-surface pl-2 text-sm"
              >
                <span className="min-w-0 break-words py-0.5">{valueText(value)}</span>
                <button
                  type="button"
                  aria-label={`Remove ${valueText(value)}`}
                  title="Remove"
                  onClick={() => {
                    onChange(values.filter((_, j) => j !== i));
                    searchRef.current?.focus();
                  }}
                  className={`flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-muted hover:text-text ${focus}`}
                >
                  <Icon name="x" size={12} />
                </button>
              </li>
            ))}
          </ul>
          <button
            type="button"
            onClick={() => {
              onChange([]);
              searchRef.current?.focus();
            }}
            className={`min-h-6 shrink-0 rounded px-1 text-xs text-muted hover:text-text ${focus}`}
          >
            Clear all
          </button>
        </div>
      )}
      <input
        ref={searchRef}
        id={id}
        data-autofocus
        type="text"
        role="combobox"
        aria-label={`Find values of ${field}`}
        aria-expanded={true}
        aria-controls={listId}
        aria-activedescendant={active >= 0 ? `${listId}-${active}` : undefined}
        aria-autocomplete="list"
        autoComplete="off"
        placeholder="Find or type a value"
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          enterPending.current = false;
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            if (active < 0 && loadedFor !== search) enterPending.current = true;
            else choose();
          } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            e.preventDefault();
            const count = entries.length;
            if (count === 0) return;
            const next = e.key === "ArrowDown" ? (active + 1) % count : (active <= 0 ? count : active) - 1;
            setActive(next);
            document.getElementById(`${listId}-${next}`)?.scrollIntoView({ block: "nearest" });
          }
        }}
        className={`min-h-7 w-full rounded-md border border-border bg-surface px-2 py-0.5 text-sm text-text ${focus}`}
      />
      <ul
        id={listId}
        role="listbox"
        aria-multiselectable="true"
        aria-label={`Values of ${field}`}
        className="max-h-56 min-h-7 w-full overflow-y-auto rounded-md border border-border bg-surface py-1 text-sm"
      >
        {entries.map((value, i) => {
          const offer = listed[i];
          const chosen = isChosen(value);
          return (
            <li
              key={offer ? `value:${value}` : "typed"}
              id={`${listId}-${i}`}
              role="option"
              aria-selected={chosen}
              // Keeps the focus, and so the keyboard, in the search box.
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                toggle(value);
                if (!offer) setText("");
              }}
              className={`flex min-h-7 cursor-pointer items-center gap-2 px-2 py-0.5 hover:bg-surface-2 ${i === active ? "bg-surface-2" : ""}`}
            >
              <span
                aria-hidden="true"
                className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border text-xs leading-none ${chosen ? "border-accent bg-accent text-accent-text" : "border-muted"}`}
              >
                {chosen ? "✓" : ""}
              </span>
              <span className="min-w-0 flex-1 break-words">{offer ? value || "(blank text)" : `Add "${value}"`}</span>
              {offer && (
                <span aria-hidden="true" className="shrink-0 text-xs tabular-nums text-muted">
                  {offer.count.toLocaleString("en-US")}
                </span>
              )}
            </li>
          );
        })}
        {entries.length === 0 && (
          <li className="px-2 py-1 text-xs text-muted">
            {offers ? "No value contains this text." : "Reading the values…"}
          </li>
        )}
        {listed.length === OFFERED && <li className="px-2 py-1 text-xs text-muted">Type to find others.</li>}
      </ul>
      {(unusedParameters.length > 0 || onNewParameter) && (
        <select
          aria-label="Add a parameter"
          value=""
          onChange={(e) => {
            if (e.target.value === "new") setCreating(true);
            else onChange([...values, { param: e.target.value.slice("param:".length) }]);
          }}
          className={`min-h-6 self-start rounded-md border border-border bg-surface px-2 py-0.5 text-xs text-text ${focus}`}
        >
          <option value="">Add a parameter…</option>
          {unusedParameters.map((p) => (
            <option key={p.name} value={`param:${p.name}`}>
              {p.name}
            </option>
          ))}
          {onNewParameter && <option value="new">New parameter…</option>}
        </select>
      )}
      {creating && onNewParameter && (
        <ParameterForm
          initial={null}
          takenNames={parameters.map((p) => p.name)}
          usedBy={[]}
          onSave={(param) => {
            onNewParameter(param);
            onChange([...values, { param: param.name }]);
            setCreating(false);
          }}
          onCancel={() => setCreating(false)}
        />
      )}
    </div>
  );
}
