import type { NumberFormat, Visual } from "../types";
import { formatValue, isPercent } from "../chartText";
import { formattableFields, withFormat } from "../model";

const CURRENCIES = ["USD", "EUR", "GBP", "JPY", "CNY", "INR", "KRW", "AUD", "CAD", "CHF", "BRL", "MXN", "SEK", "NOK", "DKK", "PLN", "ZAR"];

/** How the chart's numbers are written, for each number field it shows. */
export function NumberFormats({
  visual,
  control,
  onChange,
}: {
  visual: Visual;
  /** Classes of the inputs, shared with the panel around this. */
  control: string;
  onChange: (options: Visual["options"]) => void;
}) {
  const fields = formattableFields(visual);
  if (fields.length === 0) return null;
  return (
    <div className="flex flex-col gap-2 border-t border-border pt-3">
      <h3 className="text-xs font-medium text-muted">Number format</h3>
      {fields.map((field) => {
        const format = visual.options?.formats?.[field];
        const set = (next: NumberFormat | undefined) => onChange(withFormat(visual, field, next).options);
        const currency = format?.currency ?? "USD";
        return (
          <fieldset key={field} className="flex min-w-0 flex-col gap-1.5">
            <legend className="max-w-full truncate text-xs text-text" title={field}>
              {field}
            </legend>
            <div className="flex flex-wrap items-center gap-2">
              <select
                aria-label={`Format of ${field}`}
                className={control}
                value={format?.style ?? ""}
                onChange={(e) => {
                  const style = e.target.value as NumberFormat["style"] | "";
                  if (!style) return set(undefined);
                  const { decimals, compact } = format ?? {};
                  set({ style, decimals, compact: isPercent(style) ? undefined : compact });
                }}
              >
                <option value="">Automatic</option>
                <option value="number">Number (1,234.5)</option>
                <option value="currency">Money ($1,234.50)</option>
                <option value="percent">Percent (0.25 is 25%)</option>
                <option value="percent_value">Percent (25 is 25%)</option>
              </select>
              {format?.style === "currency" && (
                <select
                  aria-label={`Currency of ${field}`}
                  className={control}
                  value={currency}
                  onChange={(e) => set({ ...format, currency: e.target.value === "USD" ? undefined : e.target.value })}
                >
                  {(CURRENCIES.includes(currency) ? CURRENCIES : [...CURRENCIES, currency]).map((code) => (
                    <option key={code} value={code}>
                      {code}
                    </option>
                  ))}
                </select>
              )}
              {format && (
                <select
                  aria-label={`Decimals of ${field}`}
                  className={control}
                  value={format.decimals ?? ""}
                  onChange={(e) => set({ ...format, decimals: e.target.value === "" ? undefined : Number(e.target.value) })}
                >
                  <option value="">Auto decimals</option>
                  {[0, 1, 2, 3, 4].map((n) => (
                    <option key={n} value={n}>
                      {n} {n === 1 ? "decimal" : "decimals"}
                    </option>
                  ))}
                </select>
              )}
            </div>
            {format && !isPercent(format.style) && (
              <label className="flex min-h-6 items-center gap-2 text-sm text-text">
                <input
                  type="checkbox"
                  checked={Boolean(format.compact)}
                  onChange={(e) => set({ ...format, compact: e.target.checked || undefined })}
                  className="accent-[var(--accent)]"
                />
                Shorten large numbers ({formatValue({ ...format, compact: true }, 1_200_000)})
              </label>
            )}
          </fieldset>
        );
      })}
    </div>
  );
}
