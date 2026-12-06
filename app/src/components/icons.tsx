import type { ReactNode } from "react";
import type { ChartType, Family } from "../types";

/** Outline icons (24px grid, Tabler-style). Each is a list of SVG children drawn with the current colour. */
const ICONS = {
  plus: <path d="M12 5v14M5 12h14" />,
  x: <path d="M18 6L6 18M6 6l12 12" />,
  search: (
    <>
      <circle cx="10" cy="10" r="6" />
      <path d="M20 20l-5.6-5.6" />
    </>
  ),
  chevronDown: <path d="M6 9l6 6 6-6" />,
  undo: <path d="M9 14L4 9l5-5M4 9h10.5a5.5 5.5 0 010 11H11" />,
  redo: <path d="M15 14l5-5-5-5M20 9H9.5a5.5 5.5 0 000 11H13" />,
  download: <path d="M4 17v2a1 1 0 001 1h14a1 1 0 001-1v-2M7 11l5 5 5-5M12 4v12" />,
  help: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M12 17v.01M12 13.5a1.5 1.5 0 011-1.4 2.6 2.6 0 10-3.2-3.8" />
    </>
  ),
  more: <path d="M5 12h.01M12 12h.01M19 12h.01" />,
  filter: <path d="M4 4h16v2.2a1 1 0 01-.3.7L14 12.5V19l-4 2v-8.5L4.3 6.9a1 1 0 01-.3-.7z" />,
  sliders: <path d="M4 7h10M18 7h2M4 17h4M12 17h8M16 5v4M10 15v4" />,
  database: (
    <>
      <ellipse cx="12" cy="6" rx="8" ry="3" />
      <path d="M4 6v6c0 1.7 3.6 3 8 3s8-1.3 8-3V6M4 12v6c0 1.7 3.6 3 8 3s8-1.3 8-3v-6" />
    </>
  ),
  fields: <path d="M4 6h16M4 12h16M4 18h10" />,
  text: <path d="M4 19l4.5-12 4.5 12M5.7 15h5.6M16 9.5c.6-.6 1.4-1 2.3-1 1.6 0 2.7 1 2.7 2.6V19M21 13.5c-3.9 0-5.4.8-5.4 2.8 0 1.6 1.2 2.7 2.8 2.7 1.3 0 2.6-.8 2.6-2.4" />,
  number: <path d="M9 4L7 20M17 4l-2 16M4 9h16M3 15h16" />,
  calendar: (
    <>
      <rect x="4" y="5" width="16" height="16" rx="2" />
      <path d="M16 3v4M8 3v4M4 11h16" />
    </>
  ),
  toggle: (
    <>
      <rect x="2" y="7" width="20" height="10" rx="5" />
      <circle cx="16" cy="12" r="2.5" />
    </>
  ),
  fx: <path d="M10 4c-2 0-3 1-3 3v13M4 10h6M14 10l6 8M20 10l-6 8" />,
  at: (
    <>
      <circle cx="12" cy="12" r="4" />
      <path d="M16 12v1.5a2.5 2.5 0 005 0V12a9 9 0 10-5.5 8.3" />
    </>
  ),
  grip: <path d="M9 5h.01M9 12h.01M9 19h.01M15 5h.01M15 12h.01M15 19h.01" />,
  dashboard: (
    <>
      <rect x="4" y="4" width="7" height="9" rx="1" />
      <rect x="13" y="4" width="7" height="5" rx="1" />
      <rect x="4" y="15" width="7" height="5" rx="1" />
      <rect x="13" y="11" width="7" height="9" rx="1" />
    </>
  ),
  chart: <path d="M4 20h16M7 16v-5M12 16V6M17 16v-8" />,
  warning: <path d="M12 9v4M12 17h.01M10.3 3.9L2.4 18a2 2 0 001.7 3h15.8a2 2 0 001.7-3L13.7 3.9a2 2 0 00-3.4 0z" />,
} satisfies Record<string, ReactNode>;

export type IconName = keyof typeof ICONS;

/** An outline icon. Decorative unless the caller labels the control it sits in. */
export function Icon({ name, size = 16, className = "" }: { name: IconName; size?: number; className?: string }) {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 24 24"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth="1.75"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={`shrink-0 ${className}`}
    >
      {ICONS[name]}
    </svg>
  );
}

const TYPE_ICON: Record<Family, { icon: IconName; label: string }> = {
  number: { icon: "number", label: "number" },
  text: { icon: "text", label: "text" },
  date: { icon: "calendar", label: "date" },
  bool: { icon: "toggle", label: "true or false" },
  other: { icon: "help", label: "other type" },
};

/**
 * Type icon for a field, coloured by its role: teal for dimensions, blue for measures, as the
 * shelf chips are. Decorative: the field's type is also in its tooltip.
 */
export function TypeBadge({ family, role }: { family: Family; role: "measure" | "dimension" }) {
  const type = TYPE_ICON[family];
  return (
    <span
      aria-hidden="true"
      title={`${type.label} (${role})`}
      className={`inline-flex h-5 w-5 shrink-0 items-center justify-center rounded ${
        role === "measure" ? "bg-measure-bg text-measure" : "bg-dim-bg text-dim"
      }`}
    >
      <Icon name={type.icon} size={14} />
    </span>
  );
}

const CHART_PATHS: Record<ChartType, ReactNode> = {
  bar: (
    <>
      <rect x="3" y="11" width="4" height="10" rx="1" />
      <rect x="10" y="6" width="4" height="15" rx="1" />
      <rect x="17" y="3" width="4" height="18" rx="1" />
    </>
  ),
  line: (
    <>
      <path d="M3 18l5-6 4 3 8-10" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" />
      <circle cx="8" cy="12" r="1.6" />
      <circle cx="12" cy="15" r="1.6" />
      <circle cx="20" cy="5" r="1.6" />
    </>
  ),
  scatter: (
    <>
      <circle cx="6" cy="16" r="2" />
      <circle cx="10" cy="9" r="2" />
      <circle cx="14" cy="14" r="2" />
      <circle cx="18" cy="6" r="2" />
      <circle cx="19" cy="18" r="1.5" />
    </>
  ),
  table: (
    <path
      d="M4 4h16a1 1 0 011 1v14a1 1 0 01-1 1H4a1 1 0 01-1-1V5a1 1 0 011-1zm1 5v3h4V9zm6 0v3h8V9zm-6 5v4h4v-4zm6 0v4h8v-4z"
      fillRule="evenodd"
    />
  ),
  area: (
    <>
      <path d="M3 20V14l5-5 4 3 9-8v16z" opacity=".45" />
      <path d="M3 14l5-5 4 3 9-8" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" />
    </>
  ),
  pie: (
    <>
      <path d="M11 3.05A9 9 0 1020.95 13H11z" opacity=".55" />
      <path d="M13 3.05V11h7.95A9 9 0 0013 3.05z" />
    </>
  ),
  histogram: (
    <>
      <rect x="2" y="14" width="4" height="7" />
      <rect x="6" y="8" width="4" height="13" opacity=".8" />
      <rect x="10" y="4" width="4" height="17" />
      <rect x="14" y="9" width="4" height="12" opacity=".8" />
      <rect x="18" y="15" width="4" height="6" />
    </>
  ),
  kpi: (
    <>
      <rect x="2" y="5" width="20" height="14" rx="2" fill="none" stroke="currentColor" strokeWidth="1.75" />
      <path d="M6 15V9l2 3 2-3v6M13 9h3a2 2 0 010 4h-3v2M13 9v4" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
    </>
  ),
  combo: (
    <>
      <rect x="3" y="12" width="4" height="9" rx="1" opacity=".55" />
      <rect x="10" y="9" width="4" height="12" rx="1" opacity=".55" />
      <rect x="17" y="14" width="4" height="7" rx="1" opacity=".55" />
      <path d="M3 9l7-5 7 6 4-3" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" />
    </>
  ),
  treemap: (
    <>
      <rect x="3" y="3" width="10" height="18" rx="1" />
      <rect x="14" y="3" width="7" height="10" rx="1" opacity=".7" />
      <rect x="14" y="14" width="7" height="7" rx="1" opacity=".4" />
    </>
  ),
  waterfall: (
    <>
      <rect x="2" y="10" width="4" height="11" />
      <rect x="7" y="5" width="4" height="5" opacity=".7" />
      <rect x="12" y="5" width="4" height="7" opacity=".4" />
      <rect x="17" y="12" width="5" height="9" />
    </>
  ),
  boxplot: (
    <>
      <path d="M7 3v4M7 17v4M17 6v3M17 16v3M5 3h4M5 21h4M15 6h4M15 19h4" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
      <rect x="4" y="7" width="6" height="10" rx="1" opacity=".7" />
      <rect x="14" y="9" width="6" height="7" rx="1" opacity=".7" />
      <path d="M4 12h6M14 13h6" stroke="currentColor" strokeWidth="1.5" />
    </>
  ),
  map: (
    <>
      <path d="M3 6l6-3 6 3 6-3v15l-6 3-6-3-6 3z" opacity=".35" />
      <path d="M9 3v15M15 6v15" fill="none" stroke="currentColor" strokeWidth="1.5" />
      <circle cx="12" cy="10" r="2.5" />
    </>
  ),
  heatmap: (
    <>
      <rect x="3" y="3" width="8" height="8" rx="1" opacity=".35" />
      <rect x="13" y="3" width="8" height="8" rx="1" opacity=".7" />
      <rect x="3" y="13" width="8" height="8" rx="1" opacity=".9" />
      <rect x="13" y="13" width="8" height="8" rx="1" opacity=".5" />
    </>
  ),
};

/** Small glyph for a chart type. Decorative: the chart's name is shown beside it. */
export function ChartIcon({ chart }: { chart: ChartType }) {
  return (
    <svg aria-hidden="true" viewBox="0 0 24 24" width="18" height="18" fill="currentColor" className="mx-auto mb-0.5">
      {CHART_PATHS[chart]}
    </svg>
  );
}

/** Disclosure arrow for collapsible sections. Decorative: the button's text carries the meaning. */
export function Chevron({ open }: { open: boolean }) {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 16 16"
      width="12"
      height="12"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={`shrink-0 transition-transform motion-reduce:transition-none ${open ? "rotate-90" : ""}`}
    >
      <path d="M6 4l4 4-4 4" />
    </svg>
  );
}

/**
 * A section heading that shows or hides its content. The button carries
 * `aria-expanded` and controls the panel whose id is `controls`.
 */
export function SectionToggle({
  title,
  count,
  open,
  controls,
  headingId,
  onToggle,
}: {
  title: string;
  count?: number;
  open: boolean;
  controls: string;
  headingId?: string;
  onToggle: () => void;
}) {
  return (
    <h2 id={headingId} className="min-w-0 flex-1">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={controls}
        onClick={onToggle}
        className="flex min-h-7 w-full items-center gap-1.5 rounded px-1 text-left text-sm font-semibold text-text hover:text-accent focus-visible:outline-2 focus-visible:outline-accent"
      >
        <Chevron open={open} />
        <span className="min-w-0">
          {title}
          {count !== undefined && <span className="font-normal"> ({count})</span>}
        </span>
      </button>
    </h2>
  );
}
