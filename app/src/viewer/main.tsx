// The interactive report viewer: what a single-file HTML report (written by
// `dv_render::interactive`) loads to show its dashboards. It runs the report on the web engine
// (DuckDB-Wasm and dv-wasm), from tables the page carries, so nothing is uploaded and nothing
// is installed. Readers can switch dashboards, change parameters and dashboard filters, and click
// a chart to filter the others; they cannot edit or save.

import { StrictMode, useMemo, useState } from "react";
import { createRoot } from "react-dom/client";

import "../index.css";
import { DashboardEditor } from "../components/Dashboards";
import { ParameterValuesBar } from "../components/Parameters";
import { parameterIssues } from "../model";
import type { ColumnView, Dashboard, OpenedReport, Report } from "../types";
import { engine, guard } from "../web/engine";
import { putFile } from "../web/files";

export interface ViewerInput {
  report: Report;
  tables: { name: string; bytes: Uint8Array }[];
}

/** Starts the viewer in `root`. Rejects if the report cannot be opened. */
export async function start(root: HTMLElement, input: ViewerInput): Promise<void> {
  for (const table of input.tables) putFile(`${table.name}.arrow`, table.bytes);
  const opened: OpenedReport = await guard(() => engine.openReportText(JSON.stringify(input.report), `${input.report.name}.dvz`));
  createRoot(root).render(
    <StrictMode>
      <Viewer opened={opened} />
    </StrictMode>,
  );
}

/** The report's dashboards, or one that shows every chart, two to a row, when it has none. */
export function dashboardsOf(report: Report): Dashboard[] {
  if ((report.dashboards ?? []).length > 0) return report.dashboards ?? [];
  return [
    {
      id: "all",
      title: report.name,
      columns: 12,
      row_height: 40,
      items: report.visuals.map((v, i) => ({ visual: v.id, x: (i % 2) * 6, y: Math.floor(i / 2) * 8, w: 6, h: 8 })),
    },
  ];
}

function Viewer({ opened }: { opened: OpenedReport }) {
  const [report, setReport] = useState(opened.report);
  const dashboards = useMemo(() => dashboardsOf(report), [report]);
  const [current, setCurrent] = useState(dashboards[0]?.id ?? "");
  const [values, setValues] = useState<Record<string, string>>({});
  const schemas = useMemo<Record<string, ColumnView[]>>(
    () => Object.fromEntries(opened.datasets.map((d) => [d.name, d.columns])),
    [opened.datasets],
  );
  const issues = useMemo(() => parameterIssues(report.parameters, values), [report.parameters, values]);
  const dashboard = dashboards.find((d) => d.id === current) ?? dashboards[0];
  return (
    <div className="flex h-screen flex-col gap-3 bg-bg p-3 text-fg">
      <header className="flex flex-wrap items-center gap-3">
        <h1 className="text-lg font-semibold">{report.name}</h1>
        {dashboards.length > 1 && (
          <nav aria-label="Dashboards" className="flex flex-wrap gap-1">
            {dashboards.map((d) => (
              <button
                key={d.id}
                type="button"
                aria-current={d.id === dashboard?.id ? "page" : undefined}
                className={`rounded-md border px-2 py-1 text-sm ${d.id === dashboard?.id ? "border-accent bg-accent/10" : "border-border"}`}
                onClick={() => setCurrent(d.id)}
              >
                {d.title}
              </button>
            ))}
          </nav>
        )}
      </header>
      {report.parameters.length > 0 && (
        <ParameterValuesBar
          parameters={report.parameters}
          values={values}
          issues={issues}
          onChange={(name, text) => setValues((v) => ({ ...v, [name]: text }))}
          onReset={() => setValues({})}
        />
      )}
      {dashboard ? (
        <main className="flex min-h-0 flex-1 flex-col">
          <DashboardEditor
            key={dashboard.id}
            report={report}
            dashboard={dashboard}
            mode="view"
            schemas={schemas}
            values={values}
            blocked={Object.keys(issues).length > 0}
            // Filters changed in the viewer last until the page is closed.
            onSave={(d) =>
              setReport((r) => ({
                ...r,
                dashboards: (r.dashboards ?? []).some((x) => x.id === d.id)
                  ? (r.dashboards ?? []).map((x) => (x.id === d.id ? d : x))
                  : [...(r.dashboards ?? []), d],
              }))
            }
            onOpen={() => undefined}
          />
        </main>
      ) : (
        <p>This report has no charts.</p>
      )}
      <footer className="text-xs text-muted">Made with Davilize. The data stays in this file and your browser.</footer>
    </div>
  );
}
