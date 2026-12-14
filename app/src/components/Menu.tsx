import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from "react";

import { Icon, type IconName } from "./icons";

export interface MenuItem {
  label: string;
  onSelect: () => void;
  icon?: IconName;
  title?: string;
  disabled?: boolean;
  /** For a choice among items: shown with a check and announced as a radio item. */
  checked?: boolean;
  /** Draws a divider above the item. */
  separator?: boolean;
  danger?: boolean;
}

/** Where a floating menu or popover opens: under its button, lined up with its left or right edge. */
function placeUnder(button: HTMLElement | null, align: "left" | "right", width = 0): Record<string, number> {
  const rect = button?.getBoundingClientRect();
  if (!rect) return { left: 0, top: 0 };
  return align === "right"
    ? { right: Math.max(8, window.innerWidth - rect.right), top: rect.bottom + 4 }
    : { left: Math.max(8, Math.min(rect.left, window.innerWidth - width - 8)), top: rect.bottom + 4 };
}

/** Closes when the pointer goes down outside `ref` while `open`. */
function useOutsideClose(open: boolean, ref: React.RefObject<HTMLElement | null>, close: () => void) {
  useEffect(() => {
    if (!open) return;
    function onPointerDown(e: PointerEvent) {
      if (!ref.current?.contains(e.target as Node)) close();
    }
    document.addEventListener("pointerdown", onPointerDown);
    return () => document.removeEventListener("pointerdown", onPointerDown);
  }, [open, ref, close]);
}

/**
 * A button that opens a menu of actions. Arrow keys move through the items, Escape closes the
 * menu and returns focus to the button, and an outside click closes it.
 */
export function MenuButton({
  children,
  menuLabel,
  items,
  className,
  ariaLabel,
  title,
  disabled,
  align = "left",
}: {
  children: ReactNode;
  menuLabel: string;
  items: MenuItem[];
  className: string;
  ariaLabel?: string;
  title?: string;
  disabled?: boolean;
  align?: "left" | "right";
}) {
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState<Record<string, number>>({ left: 0, top: 0 });
  const wrapRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const itemRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const close = useRef(() => setOpen(false)).current;
  useOutsideClose(open, wrapRef, close);

  useEffect(() => {
    if (open) itemRefs.current.find((el) => el && !el.disabled)?.focus();
  }, [open]);

  function onKeyDown(e: ReactKeyboardEvent<HTMLDivElement>) {
    const enabled = itemRefs.current.filter((el): el is HTMLButtonElement => Boolean(el && !el.disabled));
    const index = enabled.findIndex((el) => el === document.activeElement);
    let next: number | undefined;
    if (e.key === "ArrowDown") next = (index + 1) % enabled.length;
    else if (e.key === "ArrowUp") next = (index - 1 + enabled.length) % enabled.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = enabled.length - 1;
    else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
      buttonRef.current?.focus();
      return;
    } else if (e.key === "Tab") {
      setOpen(false);
      return;
    }
    if (next === undefined) return;
    e.preventDefault();
    enabled[next]?.focus();
  }

  return (
    <div ref={wrapRef} className="relative" onKeyDown={open ? onKeyDown : undefined}>
      <button
        ref={buttonRef}
        type="button"
        className={className}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={ariaLabel}
        title={title}
        disabled={disabled}
        onClick={() => {
          setAt(placeUnder(buttonRef.current, align));
          setOpen((o) => !o);
        }}
      >
        {children}
      </button>
      {open && (
        <div
          role="menu"
          aria-label={menuLabel}
          style={{ position: "fixed", ...at }}
          className="z-40 flex min-w-48 flex-col rounded-md border border-border bg-surface p-1 shadow-lg"
        >
          {items.map((item, i) => (
            <div key={`${item.label}-${i}`} className={item.separator ? "mt-1 border-t border-border pt-1" : undefined}>
              <button
                ref={(el) => {
                  itemRefs.current[i] = el;
                }}
                role={item.checked === undefined ? "menuitem" : "menuitemradio"}
                aria-checked={item.checked}
                type="button"
                disabled={item.disabled}
                title={item.title}
                onClick={() => {
                  setOpen(false);
                  item.onSelect();
                }}
                className={`flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50 ${
                  item.danger ? "text-danger" : "text-text"
                }`}
              >
                {item.checked !== undefined ? (
                  <span aria-hidden="true" className="w-4 text-accent">
                    {item.checked ? "✓" : ""}
                  </span>
                ) : (
                  item.icon && <Icon name={item.icon} size={15} className="text-muted" />
                )}
                {item.label}
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/**
 * A button that opens a small dialog of controls under it (for example a filter's editor).
 * Escape or an outside click closes it; `children` receives a function that closes it.
 */
/** The width of a popover where the window allows it: 26rem. */
const POPOVER_WIDTH = 416;

export function PopoverButton({
  trigger,
  dialogLabel,
  className,
  ariaLabel,
  title,
  children,
  align = "left",
  initialOpen = false,
}: {
  trigger: ReactNode;
  dialogLabel: string;
  className: string;
  ariaLabel?: string;
  title?: string;
  children: (close: () => void) => ReactNode;
  align?: "left" | "right";
  /** Opens on first render, for example for a filter that was just added. */
  initialOpen?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState<Record<string, number>>({ left: 0, top: 0 });
  const wrapRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!initialOpen) return;
    setAt(placeUnder(buttonRef.current, align, POPOVER_WIDTH));
    setOpen(true);
    // Only on mount.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const dialogRef = useRef<HTMLDivElement>(null);
  const close = useRef(() => setOpen(false)).current;
  useOutsideClose(open, wrapRef, close);

  useEffect(() => {
    const dialog = open ? dialogRef.current : null;
    const first = dialog?.querySelector<HTMLElement>("[data-autofocus]") ?? dialog?.querySelector<HTMLElement>("select, input, button, textarea");
    first?.focus();
  }, [open]);

  return (
    <div
      ref={wrapRef}
      className="relative"
      onKeyDown={(e) => {
        if (open && e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          setOpen(false);
          buttonRef.current?.focus();
        }
      }}
    >
      <button
        ref={buttonRef}
        type="button"
        className={className}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={ariaLabel}
        title={title}
        onClick={() => {
          setAt(placeUnder(buttonRef.current, align, POPOVER_WIDTH));
          setOpen((o) => !o);
        }}
      >
        {trigger}
      </button>
      {open && (
        <div
          ref={dialogRef}
          role="dialog"
          aria-label={dialogLabel}
          style={{ position: "fixed", ...at }}
          className="z-40 flex max-h-[70vh] w-[min(26rem,calc(100vw-1rem))] flex-col gap-2 overflow-y-auto rounded-md border border-border bg-surface p-3 shadow-lg"
        >
          {children(() => {
            setOpen(false);
            buttonRef.current?.focus();
          })}
        </div>
      )}
    </div>
  );
}
