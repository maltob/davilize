import { useEffect, useId, useState } from "react";
import { api } from "../api";

/** Values offered at once. Typing narrows them, so a column with more is still easy to search. */
export const OFFERED = 50;

interface Offer {
  value: string;
  count: number;
}

/**
 * A column's most common values that contain `search`, read while `open`. `offers` is null until
 * the first are in, and when they can't be read: the list is a convenience, values can be typed.
 */
export function useColumnValues(dataset: string | undefined, field: string, search: string, open: boolean) {
  const [state, setState] = useState<{ offers: Offer[] | null; loadedFor: string | null }>({ offers: null, loadedFor: null });
  useEffect(() => {
    if (!open || !dataset) return;
    let current = true;
    const timer = window.setTimeout(
      () => {
        api
          .columnValues(dataset, field, search, OFFERED)
          .then((table) => {
            if (!current) return;
            const offers = table.rows.map((row) => ({ value: row[0] ?? "", count: Number(row[1]) }));
            setState({ offers, loadedFor: search });
          })
          .catch(() => current && setState({ offers: null, loadedFor: search }));
      },
      search ? 200 : 0,
    );
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [open, dataset, field, search]);
  return state;
}

/**
 * A filter's typed value, with the column's own values offered below it: the most common first,
 * narrowed to those containing the typed text. Any other text can still be typed. Without
 * `dataset` it is a plain text box.
 */
export function ValueInput({
  id,
  label,
  numeric,
  value,
  dataset,
  field,
  className,
  onCommit,
}: {
  id: string;
  label: string;
  numeric: boolean;
  value: string;
  dataset?: string;
  field: string;
  className: string;
  onCommit: (text: string) => void;
}) {
  const [text, setText] = useState(value);
  // Follow edits made elsewhere (a removed filter shifts rows), but keep typing in progress.
  useEffect(() => setText(value), [value]);
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(-1);
  const listId = useId();
  // A value already chosen is not a search: opening the list then shows every value.
  const search = text === value ? "" : text;

  const { offers } = useColumnValues(dataset, field, search, open);
  useEffect(() => setActive(-1), [offers]);

  const commit = (next: string) => {
    setText(next);
    setOpen(false);
    if (next !== value) onCommit(next);
  };
  const showing = open && offers !== null;

  return (
    <>
      <input
        id={id}
        type="text"
        inputMode={numeric ? "decimal" : undefined}
        role={dataset ? "combobox" : undefined}
        aria-expanded={dataset ? showing : undefined}
        aria-controls={showing ? listId : undefined}
        aria-activedescendant={showing && active >= 0 ? `${listId}-${active}` : undefined}
        aria-autocomplete={dataset ? "list" : undefined}
        autoComplete="off"
        aria-label={`${label} value`}
        placeholder={dataset ? "Type or choose" : numeric ? "number" : "value"}
        value={text}
        onFocus={() => setOpen(true)}
        onClick={() => setOpen(true)}
        onChange={(e) => {
          setText(e.target.value);
          setOpen(true);
        }}
        onBlur={() => commit(text)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            commit((showing && offers[active]?.value) || text);
          } else if (e.key === "Escape" && showing) {
            // Closes the list only, not the filter's window around it.
            e.stopPropagation();
            e.nativeEvent.stopImmediatePropagation();
            setOpen(false);
          } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && dataset) {
            e.preventDefault();
            setOpen(true);
            const count = offers?.length ?? 0;
            if (count === 0) return;
            const next = e.key === "ArrowDown" ? (active + 1) % count : (active <= 0 ? count : active) - 1;
            setActive(next);
            document.getElementById(`${listId}-${next}`)?.scrollIntoView({ block: "nearest" });
          }
        }}
        className={className}
      />
      {showing && (
        <ul
          id={listId}
          role="listbox"
          aria-label={`Values of ${field}`}
          className="max-h-48 w-full overflow-y-auto rounded-md border border-border bg-surface py-1 text-sm"
        >
          {offers.length === 0 && <li className="px-2 py-1 text-xs text-muted">No value contains this text.</li>}
          {offers.map((offer, i) => (
            <li
              key={offer.value}
              id={`${listId}-${i}`}
              role="option"
              aria-selected={offer.value === value}
              // Before the text box loses focus, which would commit the typed text instead.
              onMouseDown={(e) => {
                e.preventDefault();
                commit(offer.value);
              }}
              className={`flex min-h-6 cursor-pointer items-center justify-between gap-3 px-2 py-0.5 hover:bg-surface-2 ${i === active ? "bg-surface-2" : ""} ${offer.value === value ? "font-medium" : ""}`}
            >
              <span className="min-w-0 truncate" title={offer.value}>
                {offer.value || "(blank text)"}
              </span>
              <span aria-hidden="true" className="shrink-0 text-xs tabular-nums text-muted">
                {offer.count.toLocaleString("en-US")}
              </span>
            </li>
          ))}
          {offers.length === OFFERED && <li className="px-2 py-1 text-xs text-muted">Type to find others.</li>}
        </ul>
      )}
    </>
  );
}
