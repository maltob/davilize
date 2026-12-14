import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import {
  api,
  DATA_EXTENSIONS,
  pickDataFiles,
  pickFileToImport,
  pickProjectFolderToImport,
  pickFolder,
  pickReportToOpen,
  pickReportToSave,
  toApiError,
} from "./api";
import { ChartView, ShowTableToggle, isTableSpec } from "./components/ChartView";
import { DashboardsPanel } from "./components/Dashboards";
import { DataGrid } from "./components/DataGrid";
import { DataPanel, FIELD_MIME, type FieldTarget } from "./components/DataPanel";
import { HelpDialog } from "./components/HelpDialog";
import { CredentialDialog, DatabaseDialog, SignInDialog, WebSourceDialog } from "./components/Connections";
import { Welcome } from "./components/Welcome";
import { ParameterValuesBar } from "./components/Parameters";
import { Icon } from "./components/icons";
import { MenuButton } from "./components/Menu";
import { CrowdedNote, StartChart, TryCharts, applyRecommendation } from "./components/CanvasHelp";
import { readSpec } from "./chartText";
import { recommendCharts, type Recommendation } from "./recommend";
import { AxisShelves, MarksCard, ShelvesHint } from "./components/Shelves";
import { canRedo, canUndo, createHistory, push, redo, redoLabel, replace, undo, undoLabel, type History } from "./history";
import { bumpDataVersion, useDatasetTable, useRender } from "./hooks";
import {
  inheritFormats,
  addJoinedDataset,
  applySlots,
  newFilter,
  withoutUnfinishedFilters,
  autoTitle,
  blankDashboard,
  blankVisual,
  dashboardsWithVisual,
  datasetDependents,
  datasetOf,
  datasetsToRefresh,
  emptySlots,
  hasFields,
  newVisualId,
  paramText,
  parameterIssues,
  expectedKind,
  pillFor,
  smartSlot,
  switchChart,
  removeDataset,
  replaceDashboard,
  replaceDataset,
  requestValues,
  slotsFromVisual,
  withCalculatedField,
  withoutDashboard,
  withoutVisualPlacements,
  withoutCalculatedField,
  withoutParameter,
  withParameter,
  type Pill,
  type Slot,
} from "./model";
import { clearDraft, restoreDraft, writeDraft } from "./web/api";
import { isWeb, WEB_EXPORT_FORMATS } from "./web/platform";
import { onEngineStarting } from "./web/status";
import { canLinkFolder, linkFolder, linkedFolder, reconnectFolder } from "./web/folder";
import type { ApiError, CalculatedField, ColumnView, Dashboard, DatabaseSource, Dataset, DbKind, OpenedReport, Parameter, Report, Source, Visual } from "./types";

const ALL_EXPORT_FORMATS = [
  { value: "interactive", label: "Interactive report (HTML, engine from the web)" },
  { value: "interactive-offline", label: "Interactive report, offline (HTML, about 20 MB)" },
  { value: "html", label: "HTML page" },
  { value: "xlsx", label: "Excel workbook" },
  { value: "csv", label: "CSV per chart" },
  { value: "png", label: "PNG image" },
  { value: "pdf", label: "PDF document" },
  { value: "twb", label: "Tableau workbook (.twb)" },
  { value: "twbx", label: "Tableau packaged (.twbx)" },
  { value: "pbit", label: "Power BI template (.pbit)" },
  { value: "pbip", label: "Power BI project folder" },
  { value: "pbix", label: "Power BI file (.pbix, data snapshot)" },
];

const EXPORT_FORMATS = isWeb
  ? ALL_EXPORT_FORMATS.filter((f) => WEB_EXPORT_FORMATS.includes(f.value))
  : ALL_EXPORT_FORMATS;

/** Exports that keep Postgres and MySQL/MariaDB sources connected (desktop only). */
const LIVE_EXPORT_FORMATS = [
  { value: "twb-live", label: "Tableau workbook, live database (.twb)" },
  { value: "pbit-live", label: "Power BI template, live database (.pbit)" },
  { value: "pbip-live", label: "Power BI project, live database" },
];

/** The export menu for `report`: live variants when it reads a Postgres or MySQL database. */
function exportFormats(report: Report) {
  const live = !isWeb && report.sources.some((s) => s.type === "database" && (s.kind === "postgres" || s.kind === "mysql"));
  return live ? [...EXPORT_FORMATS, ...LIVE_EXPORT_FORMATS] : EXPORT_FORMATS;
}

type ToastTone = "info" | "success" | "error";
interface Toast {
  id: number;
  tone: ToastTone;
  text: string;
}
type View = "builder" | "report";

/** One tab in the strip along the bottom: the overview, a chart, or a dashboard. */
interface TabItem {
  key: string;
  label: string;
  kind: "overview" | "chart" | "dashboard";
  active: boolean;
  select: () => void;
}

/** A small grid mark that tells a dashboard tab from a chart tab. */
function DashboardGlyph() {
  return (
    <svg aria-hidden="true" viewBox="0 0 24 24" className="h-3.5 w-3.5 shrink-0" fill="none" stroke="currentColor" strokeWidth="2" strokeLinejoin="round">
      <rect x="3" y="3" width="8" height="8" />
      <rect x="13" y="3" width="8" height="5" />
      <rect x="13" y="10" width="8" height="11" />
      <rect x="3" y="13" width="8" height="8" />
    </svg>
  );
}

const TOAST_MS = 6000;
const TOAST_LIMIT = 4;
const PANEL_MIN = 220;
const PANEL_MAX = 480;
const PANEL_DEFAULT = 300;
const PANEL_STEP = 4;
const LAYOUT_KEY = "davilize.layout";

interface LayoutPrefs {
  panelWidth: number;
  panelCollapsed: boolean;
  /** The chart settings inspector on the right of the chart builder. */
  inspectorOpen: boolean;
}
const DEFAULT_LAYOUT: LayoutPrefs = { panelWidth: PANEL_DEFAULT, panelCollapsed: false, inspectorOpen: true };

function clampPanel(width: number): number {
  return Math.min(PANEL_MAX, Math.max(PANEL_MIN, Math.round(width)));
}

/** Reads the saved data panel layout. Storage may be unavailable or hold junk, so failures fall back to the defaults. */
function loadLayout(): LayoutPrefs {
  try {
    const raw = window.localStorage.getItem(LAYOUT_KEY);
    if (!raw) return firstLayout();
    const saved = JSON.parse(raw) as Partial<LayoutPrefs> | null;
    return {
      panelWidth:
        typeof saved?.panelWidth === "number" && Number.isFinite(saved.panelWidth) ? clampPanel(saved.panelWidth) : PANEL_DEFAULT,
      // A narrow window always starts with the panel hidden, whatever a wider window saved.
      panelCollapsed: saved?.panelCollapsed === true || narrowWindow(),
      inspectorOpen: typeof saved?.inspectorOpen === "boolean" ? saved.inspectorOpen : !narrowWindow(),
    };
  } catch {
    return firstLayout();
  }
}

/** Layout before the user has chosen one: on a narrow window the data panel starts hidden, so the chart gets the room. */
function firstLayout(): LayoutPrefs {
  return { ...DEFAULT_LAYOUT, panelCollapsed: narrowWindow(), inspectorOpen: !narrowWindow() };
}

function narrowWindow(): boolean {
  return window.innerWidth < 900;
}

function saveLayout(prefs: LayoutPrefs) {
  try {
    window.localStorage.setItem(LAYOUT_KEY, JSON.stringify(prefs));
  } catch {
    // Storage may be unavailable. The layout is then simply not remembered.
  }
}

/** Adds a toast. When the stack is full the oldest non-error toast leaves first, so errors stay until dismissed. */
function addToast(list: Toast[], next: Toast): Toast[] {
  const out = [...list, next];
  while (out.length > TOAST_LIMIT) {
    const index = out.findIndex((t) => t.tone !== "error");
    if (index === -1) break;
    out.splice(index, 1);
  }
  return out;
}

function newReport(): Report {
  return { version: 1, name: "Untitled report", sources: [], datasets: [], visuals: [], parameters: [] };
}

const button =
  "rounded-md border border-border bg-surface px-3 py-1.5 text-sm font-medium hover:bg-surface-2 disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-accent";
const primary =
  "rounded-md bg-accent px-3 py-1.5 text-sm font-semibold text-accent-text hover:opacity-90 disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-accent";

export default function App() {
  const [hist, setHist] = useState<History<Report>>(() => createHistory(newReport()));
  const report = hist.present;
  const [reportPath, setReportPath] = useState<string | null>(null);
  const [reportDirty, setReportDirty] = useState(false);
  const [schemas, setSchemas] = useState<Record<string, ColumnView[]>>({});
  const [activeDataset, setActiveDataset] = useState<string | null>(null);
  const [draft, setDraft] = useState<Visual | null>(null);
  const [view, setView] = useState<View>("builder");
  const [bottomTab, setBottomTab] = useState<"preview" | "profile" | "search">("preview");
  const [searchText, setSearchText] = useState("");
  // The data preview is closed until asked for, so a big file is not read just to open a chart.
  const [dataOpen, setDataOpen] = useState(false);
  const [chartDrag, setChartDrag] = useState(false);
  // A dashboard that was just created opens in Edit mode.
  const [freshDashboardId, setFreshDashboardId] = useState<string | null>(null);
  // The builder's chart shows as a table instead of a chart.
  const [builderTable, setBuilderTable] = useState(false);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [helpOpen, setHelpOpen] = useState(false);
  const nextToastId = useRef(1);
  const [busy, setBusy] = useState<string | null>(null);
  const [engineStarting, setEngineStartingState] = useState(false);
  useEffect(() => onEngineStarting(setEngineStartingState), []);
  // Runtime values for the report's parameters. They are not saved in the .dvz.
  const [paramValues, setParamValues] = useState<Record<string, string>>({});
  // The dashboard shown in the Report tab, or null for "All charts".
  const [dashboardId, setDashboardId] = useState<string | null>(null);
  const [layout, setLayout] = useState<LayoutPrefs>(loadLayout);
  const tabRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const dragStart = useRef<{ x: number; width: number } | null>(null);
  const shortcutRef = useRef<(e: KeyboardEvent) => void>(() => undefined);

  const columns = useMemo(() => (draft ? schemas[draft.dataset] ?? [] : []), [draft, schemas]);
  const slots = useMemo(() => (draft ? slotsFromVisual(draft) : emptySlots()), [draft]);
  const paramIssues = useMemo(() => parameterIssues(report.parameters, paramValues), [report.parameters, paramValues]);
  const paramsBlocked = Object.keys(paramIssues).length > 0;
  const render = useRender(draft, 250, report.parameters, paramValues, paramsBlocked);
  const table = useDatasetTable(dataOpen ? activeDataset : null, bottomTab, searchText);

  const savedVisual = draft ? report.visuals.find((v) => v.id === draft.id) : undefined;
  // How many values the field on Columns has in the drawn chart, for choosing between bars and a pie.
  const xField = draft?.encodings.x ?? null;
  const categories = useMemo(() => {
    if (!render.result || !xField) return undefined;
    return new Set(readSpec(render.result.spec).rows.map((row) => String(row[xField]))).size;
  }, [render.result, xField]);
  const recommendations = useMemo(() => recommendCharts(slots, columns, categories), [slots, columns, categories]);
  // The parameters the chart being edited reads (in a filter value or its row limit), shown above the chart.
  const usedParameters = useMemo(() => {
    if (!draft) return [];
    const text = JSON.stringify([draft.filters, draft.limit ?? null]);
    return report.parameters.filter((p) => text.includes(`{"param":${JSON.stringify(p.name)}}`));
  }, [draft, report.parameters]);

  // Charts save as you edit, as sheets do in Tableau and visuals in Power BI. Quick edits to the
  // same chart form one undo step; a chart with nothing on its shelves is not saved yet.
  useEffect(() => {
    if (!draft || !hasFields(draft)) return;
    const visual: Visual = { ...draft, title: draft.title.trim() || autoTitle(draft) };
    const saved = report.visuals.find((v) => v.id === visual.id);
    if (saved && JSON.stringify(saved) === JSON.stringify(visual)) return;
    // Saved at once (not after a pause), so switching charts straight after an edit keeps it.
    changeReport(
      saved ? `Edit chart "${visual.title}"` : `Add chart "${visual.title}"`,
      (current) => ({
        ...current,
        visuals: current.visuals.some((v) => v.id === visual.id)
          ? current.visuals.map((v) => (v.id === visual.id ? visual : v))
          : [...current.visuals, visual],
      }),
      `chart:${visual.id}`,
    );
    // Runs when the chart changes; the report is read as it is at that moment.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [draft]);

  useEffect(() => {
    saveLayout(layout);
  }, [layout]);

  const dismissToast = useCallback((id: number) => setToasts((list) => list.filter((t) => t.id !== id)), []);

  function notify(text: string, tone: ToastTone = "info") {
    const id = nextToastId.current++;
    setToasts((list) => addToast(list, { id, tone, text }));
  }

  /** Runs an async action with a busy label and reports failures in a toast. */
  async function run(label: string, action: () => Promise<void>) {
    setBusy(label);
    try {
      await withSignIn(action);
    } catch (err) {
      const e: ApiError = toApiError(err);
      if (e.kind !== "cancelled") notify(e.message, "error");
    } finally {
      setBusy(null);
    }
  }

  /** A connection that needs a secret or a Microsoft sign-in, waiting for the person. */
  const [asking, setAsking] = useState<{ error: ApiError; resolve(ok: boolean): void } | null>(null);
  const [webDialog, setWebDialog] = useState(false);
  /** A linked folder the browser must be allowed to read again before the draft reopens. */
  const [folderPrompt, setFolderPrompt] = useState<string | null>(null);
  /** Why the unsaved report from last time could not be reopened. It is kept until it is, or is discarded. */
  const [restoreError, setRestoreError] = useState<string | null>(null);
  const [databaseDialog, setDatabaseDialog] = useState(false);

  /**
   * Runs `action`; when it fails for want of a connection's secret or a sign-in, asks for it and
   * runs it again (a few times at most, so a wrong secret does not loop forever).
   */
  async function withSignIn<T>(action: () => Promise<T>): Promise<T> {
    for (let attempt = 0; ; attempt++) {
      try {
        return await action();
      } catch (err) {
        const e = toApiError(err);
        if ((e.kind !== "credentials" && e.kind !== "sign_in") || attempt >= 3) throw err;
        const ok = await new Promise<boolean>((resolve) => setAsking({ error: e, resolve }));
        setAsking(null);
        if (!ok) throw { kind: "cancelled", message: "Cancelled." };
      }
    }
  }

  async function addWebSource(source: Source) {
    const existing = [...report.sources.map((s) => s.name), ...report.datasets.map((d) => d.name)];
    const added = await withSignIn(() => api.addWebSource(existing, source));
    changeReport("Add web data", (current) => ({
      ...current,
      sources: [...current.sources, added.source],
      datasets: [...current.datasets, added.dataset],
    }));
    setSchemas((current) => ({ ...current, [added.dataset.name]: added.columns }));
    selectDataset(added.dataset.name);
    notify(`Added ${added.dataset.name}`);
  }

  function existingNames() {
    return [...report.sources.map((s) => s.name), ...report.datasets.map((d) => d.name)];
  }

  /** Add → Database, first step: asks for the connection string when none is saved, then lists tables. */
  function connectDatabase(kind: DbKind, name: string) {
    return withSignIn(() => api.connectDatabase(existingNames(), kind, name));
  }

  /** Add → Database, second step: one dataset per chosen table, added with the source as one undo step. */
  async function addDatabaseTables(source: DatabaseSource, tables: string[]) {
    const added = await withSignIn(() => api.addDatabaseTables(existingNames(), source, tables));
    if (added.length === 0) return;
    changeReport(`Add database ${source.name}`, (current) => ({
      ...current,
      sources: current.sources.some((s) => s.name === source.name) ? current.sources : [...current.sources, source],
      datasets: [...current.datasets, ...added.map((a) => a.dataset)],
    }));
    setSchemas((current) => ({ ...current, ...Object.fromEntries(added.map((a) => [a.dataset.name, a.columns])) }));
    selectDataset(added[0]!.dataset.name);
    notify(added.length === 1 ? `Added ${added[0]!.dataset.name}` : `Added ${added.length} tables from ${source.name}`);
  }

  /**
   * Applies a change to the report and records it for undo. Changes that share a key
   * within the coalescing window (for example keystrokes in the report name) form one step.
   */
  function changeReport(label: string, update: (current: Report) => Report, key: string | null = null) {
    const now = Date.now();
    setHist((h) => push(h, update(h.present), label, key, now));
    setReportDirty(true);
  }

  function selectDataset(name: string) {
    setActiveDataset(name);
    if (!draft || draft.dataset !== name) {
      setDraft(blankVisual(name, newVisualId(report)));
    }
  }

  function updateDraft(change: (visual: Visual) => Visual) {
    setDraft((current) => (current ? inheritFormats(current, change(current), report.visuals) : current));
  }

  function setSlot(slot: Slot, pill: Pill | null) {
    updateDraft((visual) => applySlots(visual, { ...slotsFromVisual(visual), [slot]: pill }));
  }

  /** A shelf's field dragged onto another shelf: it moves, and a field already there swaps back. */
  function moveSlot(from: Slot, to: Slot) {
    if (from === to) return;
    updateDraft((visual) => {
      const current = slotsFromVisual(visual);
      const moving = current[from];
      if (!moving) return visual;
      // A field keeps its aggregate unless the new shelf wants the other kind (text on a measure shelf becomes a count).
      const fit = (pill: Pill | null, slot: Slot): Pill | null => {
        if (!pill) return null;
        const wanted = expectedKind(visual.chart, slot);
        const column = columns.find((c) => c.name === pill.field);
        return wanted && wanted !== pill.kind && column ? pillFor(column, slot, visual.chart) : pill;
      };
      return applySlots(visual, { ...current, [to]: fit(moving, to), [from]: fit(current[to], from) });
    });
  }

  /** A field dropped on the chart itself goes to the first shelf that suits it. */
  function dropOnChart(column: ColumnView) {
    if (draft) addField(column, smartSlot(draft.chart, column, slots));
  }

  /** A field dropped on a shelf or picked from the Add to menu. */
  function addField(column: ColumnView, target: FieldTarget) {
    if (!draft) return;
    if (target === "filter") {
      updateDraft((visual) => ({
        ...visual,
        filters: [...visual.filters, newFilter(column)],
      }));
    } else {
      setSlot(target, pillFor(column, target, draft.chart));
    }
  }

  /** A copy of a chart, opened for editing. */
  function duplicateVisual(visual: Visual) {
    const copy: Visual = { ...visual, id: newVisualId(report), title: `${visual.title || autoTitle(visual)} (copy)` };
    changeReport("Duplicate chart", (current) => ({ ...current, visuals: [...current.visuals, copy] }));
    setDraft(copy);
  }

  function deleteVisual(id: string) {
    const placedOn = dashboardsWithVisual(report, id).map((d) => d.title || d.id);
    const title = report.visuals.find((v) => v.id === id)?.title || id;
    changeReport(`Delete chart "${title}"`, (current) =>
      withoutVisualPlacements({ ...current, visuals: current.visuals.filter((v) => v.id !== id) }, id),
    );
    if (placedOn.length > 0) {
      notify(`Deleted chart "${title}". It was also removed from ${placedOn.join(", ")}.`);
    }
    if (draft?.id === id) {
      setDraft(activeDataset ? blankVisual(activeDataset, newVisualId(report)) : null);
    }
  }

  function createDashboard() {
    const dashboard = blankDashboard(report);
    changeReport("Add dashboard", (current) => replaceDashboard(current, dashboard));
    setDashboardId(dashboard.id);
    setFreshDashboardId(dashboard.id);
    setView("report");
  }

  function saveDashboard(dashboard: Dashboard) {
    changeReport("Edit dashboard", (current) => replaceDashboard(current, dashboard), `dashboard:${dashboard.id}`);
  }

  function deleteDashboard(id: string) {
    const title = report.dashboards?.find((d) => d.id === id)?.title || id;
    changeReport(`Delete dashboard "${title}"`, (current) => withoutDashboard(current, id));
    if (dashboardId === id) setDashboardId(null);
  }

  function openVisual(visual: Visual) {
    setDraft(visual);
    setActiveDataset(visual.dataset);
    setView("builder");
  }

  /**
   * Re-registers the edited dataset in the engine, then applies the change to the
   * report. A refused change (for example a bad expression) leaves everything as it was.
   */
  async function applyCalculated(dataset: string, candidate: Report, label: string): Promise<string | null> {
    if (!datasetOf(candidate, dataset)) return `Unknown dataset "${dataset}".`;
    return applyDatasets(report, candidate, label);
  }

  /**
   * Registers the datasets that change between `current` and `candidate`, and those built on them, then
   * records `candidate` for undo. When the engine refuses one, the changed datasets are registered back
   * to their current definitions and nothing is recorded.
   */
  async function applyDatasets(current: Report, candidate: Report, label: string): Promise<string | null> {
    const failure = await syncDatasets(current, candidate);
    if (failure) {
      await syncDatasets(candidate, current);
      return failure;
    }
    changeReport(label, () => candidate);
    return null;
  }

  /** Saves a joined dataset (a new one, or the one named `original`) and selects it. */
  async function saveJoinedDataset(dataset: Dataset, original: string | null): Promise<string | null> {
    const candidate = original === null ? addJoinedDataset(report, dataset) : replaceDataset(report, original, dataset);
    const label = original === null ? `Add joined dataset "${dataset.name}"` : `Edit joined dataset "${dataset.name}"`;
    const failure = await applyDatasets(report, candidate, label);
    if (failure === null) selectDataset(dataset.name);
    return failure;
  }

  async function deleteJoinedDataset(name: string): Promise<string | null> {
    const used = datasetDependents(report, name);
    if (used.length > 0) return `"${name}" is used by ${used.join(", ")}. Remove it from those first.`;
    const wasActive = activeDataset === name;
    const other = report.datasets.find((d) => d.name !== name)?.name;
    changeReport(`Delete joined dataset "${name}"`, (current) => removeDataset(current, name));
    setSchemas((current) => {
      const next = { ...current };
      delete next[name];
      return next;
    });
    if (wasActive) {
      if (other) selectDataset(other);
      else {
        setActiveDataset(null);
        setDraft(null);
      }
    }
    return null;
  }

  /** The joined dataset's form was closed without saving. The engine may hold the version checked in the form, so the saved one is registered again. */
  function cancelJoinedEdit(name: string) {
    const saved = report.datasets.find((d) => d.name === name);
    if (!saved) return;
    void api
      .registerDataset(saved)
      .then((columns) => setSchemas((current) => ({ ...current, [name]: columns })))
      .catch(() => undefined);
  }

  function saveCalculatedField(dataset: string, field: CalculatedField, original: string | null) {
    return applyCalculated(dataset, withCalculatedField(report, dataset, field, original), "Save calculated field");
  }

  function deleteCalculatedField(dataset: string, name: string) {
    return applyCalculated(dataset, withoutCalculatedField(report, dataset, name), "Delete calculated field");
  }

  function saveParameter(param: Parameter, original: string | null) {
    changeReport(`Save parameter "${param.name}"`, (current) => withParameter(current, param, original));
    setParamValues((current) => {
      const next = { ...current };
      if (original !== null) delete next[original];
      return next;
    });
  }

  function deleteParameter(name: string) {
    changeReport(`Delete parameter "${name}"`, (current) => withoutParameter(current, name));
    setParamValues((current) => {
      const next = { ...current };
      delete next[name];
      return next;
    });
  }

  /**
   * Brings the engine and the schemas in line with `after`: datasets that were added or whose definition
   * changed (calculated fields, joins, source) are registered again, in dependency order, along with the
   * datasets built on them. Removed datasets lose their schema. Returns the first failure, or null.
   */
  async function syncDatasets(before: Report, after: Report): Promise<string | null> {
    const removed = before.datasets.map((d) => d.name).filter((name) => !after.datasets.some((d) => d.name === name));
    if (removed.length > 0) {
      setSchemas((current) => {
        const next = { ...current };
        for (const name of removed) delete next[name];
        return next;
      });
    }
    let failure: string | null = null;
    const failed = new Set<string>();
    for (const dataset of datasetsToRefresh(before, after)) {
      const inputs = [dataset.source, ...(dataset.joins ?? []).map((j) => j.with)];
      if (inputs.some((input) => failed.has(input))) {
        failed.add(dataset.name);
        continue;
      }
      try {
        const refreshed = await api.registerDataset(dataset);
        setSchemas((current) => ({ ...current, [dataset.name]: refreshed }));
      } catch (err) {
        failed.add(dataset.name);
        failure ??= toApiError(err).message;
      }
    }
    return failure;
  }

  function stepHistory(direction: "undo" | "redo") {
    const label = direction === "undo" ? undoLabel(hist) : redoLabel(hist);
    if (label === null) return;
    const before = hist.present;
    const next = direction === "undo" ? undo(hist) : redo(hist);
    setHist(next);
    setReportDirty(true);
    notify(`${direction === "undo" ? "Undid" : "Redid"}: ${label}`);
    // The chart being edited follows the report, or the autosave would put the change straight back.
    if (draft) {
      const restored = next.present.visuals.find((v) => v.id === draft.id);
      if (restored) setDraft(restored);
      else if (before.visuals.some((v) => v.id === draft.id)) {
        setDraft(next.present.visuals[0] ?? (activeDataset ? blankVisual(activeDataset, newVisualId(next.present)) : null));
      }
    }
    if (dashboardId !== null && !next.present.dashboards?.some((d) => d.id === dashboardId)) {
      setDashboardId(null);
    }
    void syncDatasets(before, next.present).then((failure) => {
      if (failure) notify(failure, "error");
    });
  }

  function togglePanel() {
    setLayout((current) => ({ ...current, panelCollapsed: !current.panelCollapsed }));
  }

  function toggleInspector() {
    setLayout((current) => ({ ...current, inspectorOpen: !current.inspectorOpen }));
  }

  /** Keyboard shortcuts: Ctrl+B toggles the data panel; Ctrl+Z and Ctrl+Shift+Z / Ctrl+Y undo and redo. */
  function onShortcut(e: KeyboardEvent) {
    if (e.key === "?" && !e.ctrlKey && !e.metaKey && !e.altKey) {
      const t = e.target instanceof HTMLElement ? e.target : null;
      if (!(t && (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName)))) {
        e.preventDefault();
        setHelpOpen(true);
        return;
      }
    }
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    const key = e.key.toLowerCase();
    if (key === "b" && !e.shiftKey) {
      e.preventDefault();
      togglePanel();
      return;
    }
    // Text fields keep their own undo.
    const target = e.target instanceof HTMLElement ? e.target : null;
    if (target && (target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName))) return;
    if (key === "z" && !e.shiftKey) {
      e.preventDefault();
      stepHistory("undo");
    } else if ((key === "z" && e.shiftKey) || (key === "y" && !e.shiftKey)) {
      e.preventDefault();
      stepHistory("redo");
    }
  }
  shortcutRef.current = onShortcut;

  useEffect(() => {
    const listener = (e: KeyboardEvent) => shortcutRef.current(e);
    window.addEventListener("keydown", listener);
    return () => window.removeEventListener("keydown", listener);
  }, []);

  function onSeparatorPointerDown(e: ReactPointerEvent<HTMLDivElement>) {
    if (e.button !== 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    dragStart.current = { x: e.clientX, width: layout.panelWidth };
  }

  function onSeparatorPointerMove(e: ReactPointerEvent<HTMLDivElement>) {
    const start = dragStart.current;
    if (!start) return;
    const width = clampPanel(start.width + e.clientX - start.x);
    setLayout((current) => (current.panelWidth === width ? current : { ...current, panelWidth: width }));
  }

  function onSeparatorPointerUp(e: ReactPointerEvent<HTMLDivElement>) {
    dragStart.current = null;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
  }

  function onSeparatorKey(e: ReactKeyboardEvent<HTMLDivElement>) {
    let width: number;
    if (e.key === "ArrowLeft") width = layout.panelWidth - PANEL_STEP;
    else if (e.key === "ArrowRight") width = layout.panelWidth + PANEL_STEP;
    else if (e.key === "Home") width = PANEL_MIN;
    else if (e.key === "End") width = PANEL_MAX;
    else return;
    e.preventDefault();
    const next = clampPanel(width);
    setLayout((current) => ({ ...current, panelWidth: next }));
  }

  /** Arrow keys, Home and End move between the chart and dashboard tabs. */
  function onTabKey(e: ReactKeyboardEvent<HTMLButtonElement>, current: string) {
    const index = tabItems.findIndex((tab) => tab.key === current);
    let next: TabItem | undefined;
    if (e.key === "ArrowRight") next = tabItems[(index + 1) % tabItems.length];
    else if (e.key === "ArrowLeft") next = tabItems[(index - 1 + tabItems.length) % tabItems.length];
    else if (e.key === "Home") next = tabItems[0];
    else if (e.key === "End") next = tabItems[tabItems.length - 1];
    if (next === undefined) return;
    e.preventDefault();
    next.select();
    tabRefs.current[next.key]?.focus();
  }

  /** Switches the chart to a recommended type and look; the shelves adapt as a gallery pick does. */
  function pickRecommendation(rec: Recommendation) {
    updateDraft((v) => switchChart(v, rec.chart, applyRecommendation(v, rec).options));
  }

  /** Starts a blank chart on the dataset in use. */
  function newChart() {
    const dataset = draft?.dataset ?? activeDataset;
    if (!dataset) return;
    setDraft(blankVisual(dataset, newVisualId(report)));
    setView("builder");
  }

  async function addFiles(chosen?: string[]) {
    const paths = chosen ?? (await pickDataFiles());
    if (!paths || paths.length === 0) return;
    await run("Reading data", async () => {
      const existing = [...report.sources.map((s) => s.name), ...report.datasets.map((d) => d.name)];
      const added = await api.addDataFiles(existing, paths);
      changeReport("Add data", (current) => ({
        ...current,
        sources: [...current.sources, ...added.map((a) => a.source)],
        datasets: [...current.datasets, ...added.map((a) => a.dataset)],
      }));
      setSchemas((current) => {
        const next = { ...current };
        for (const a of added) next[a.dataset.name] = a.columns;
        return next;
      });
      if (added.length > 0 && !activeDataset) selectDataset(added[0]!.dataset.name);
    });
  }

  /**
   * Add → Linked folder (web): the page reads the folder's files in place, so Refresh data picks
   * up changes. Adds each data file in it that the report does not read yet.
   */
  async function addFolder() {
    const names = await linkFolder();
    if (!names) return;
    const used = new Set(report.sources.flatMap((s) => (s.type === "file" ? [s.path.split(/[\\/]/).pop()] : [])));
    const wanted = new Set([...DATA_EXTENSIONS, "geojson", "gpkg", "shp", "kml", "fgb"]);
    const data = names.filter((n) => wanted.has(n.split(".").pop()!.toLowerCase()) && !used.has(n));
    if (data.length === 0) {
      notify("Linked the folder. It has no data files the report does not already read.");
      return;
    }
    await addFiles(data);
  }

  /** Reads the report's data again: changed files, files in a linked folder, web sources and databases. */
  async function refreshData() {
    if (isWeb && linkedFolder() && !linkedFolder()!.connected) {
      // Asked first, while the click still counts as the person's own action.
      if (!(await reconnectFolder())) return;
    }
    await run("Refreshing data", async () => {
      const opened = await api.refreshReport(report, reportPath);
      setSchemas(Object.fromEntries(opened.datasets.map((d) => [d.name, d.columns])));
      bumpDataVersion();
      notify("Data refreshed");
    });
  }

  /** Reopens the unsaved report kept from the last visit. What stops it is shown with ways on. */
  async function restoreUnsaved() {
    // The prompts stay until the result is in: without one, autosave would take the kept draft
    // for an old one and delete it.
    try {
      const restored = await restoreDraft(() => setBusy("Reopening your unsaved report"));
      setRestoreError(null);
      setFolderPrompt(restored && "folder" in restored ? restored.folder : null);
      if (!restored || "folder" in restored) return;
      showOpened(restored.opened, restored.path, true);
      notify("Your unsaved changes from last time are back.");
    } catch (e) {
      setFolderPrompt(null);
      setRestoreError(toApiError(e).message);
    } finally {
      setBusy(null);
    }
  }

  /** After a reload: allows reading the linked folder again, then reopens the unsaved report. */
  async function reconnectAndRestore() {
    if (await reconnectFolder()) await restoreUnsaved();
  }

  /** Takes the unsaved report's data files again, then reopens it. */
  async function chooseAndRestore() {
    if (await pickDataFiles()) await restoreUnsaved();
  }

  async function openReport() {
    const path = await pickReportToOpen();
    if (!path) return;
    await openReportAt(path);
  }

  async function openSample() {
    try {
      await openReportAt(await api.createSampleReport());
    } catch (e) {
      notify(toApiError(e).message, "error");
    }
  }

  async function importReport(project = false) {
    const path = project ? await pickProjectFolderToImport() : await pickFileToImport();
    if (!path) return;
    await run("Importing", async () => {
      const imported = await api.importReport(path);
      const opened = imported.opened;
      setHist(createHistory(opened.report));
      setReportPath(opened.path);
      setReportDirty(false);
      setParamValues({});
      setDashboardId(null);
      setSchemas(Object.fromEntries(opened.datasets.map((d) => [d.name, d.columns])));
      const first = opened.report.visuals[0];
      const dataset = first?.dataset ?? opened.report.datasets[0]?.name ?? null;
      setActiveDataset(dataset);
      setDraft(first ?? (dataset ? blankVisual(dataset, newVisualId(opened.report)) : null));
      setView("builder");
      const skipped = imported.warnings.length;
      const detail = skipped
        ? ` ${skipped} item(s) could not be converted: ${imported.warnings.slice(0, 3).join("; ")}${skipped > 3 ? "; ..." : ""}`
        : "";
      notify(`Imported to ${opened.path}.${detail}`, skipped ? "info" : "success");
    });
  }

  /** Shows an opened report: its first chart in the builder, with a fresh undo history. */
  function showOpened(opened: OpenedReport, path: string | null, dirty: boolean) {
    setHist(createHistory(opened.report));
    setReportPath(path);
    setReportDirty(dirty);
    setParamValues({});
    setDashboardId(null);
    setSchemas(Object.fromEntries(opened.datasets.map((d) => [d.name, d.columns])));
    const first = opened.report.visuals[0];
    const dataset = first?.dataset ?? opened.report.datasets[0]?.name ?? null;
    setActiveDataset(dataset);
    setDraft(first ?? (dataset ? blankVisual(dataset, newVisualId(opened.report)) : null));
    setView("builder");
  }

  async function openReportAt(path: string) {
    await run("Opening report", async () => {
      const opened = await api.openReport(path);
      showOpened(opened, opened.path, false);
      notify(`Opened ${opened.path}`);
    });
  }

  // Web version: unsaved work is kept in this browser as you edit and comes back on the next
  // visit, since a saved report is a download the page cannot write over. Nothing is kept or
  // cleared until the previous visit's work has been looked for, so it is not thrown away first.
  const [draftChecked, setDraftChecked] = useState(!isWeb);
  // Until then nothing may be added or opened: reading the same files twice at once fails.
  const working = busy !== null || !draftChecked;
  useEffect(() => {
    if (!isWeb) return;
    void restoreUnsaved().finally(() => setDraftChecked(true));
    // Once, on the first visit to the page.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    // While the last visit's work waits to be reopened, the kept draft stays as it is.
    if (!isWeb || !draftChecked || folderPrompt || restoreError) return;
    if (!reportDirty) {
      void clearDraft();
      return;
    }
    const timer = window.setTimeout(() => void writeDraft(report, reportPath), 300);
    return () => window.clearTimeout(timer);
  }, [draftChecked, report, reportPath, reportDirty, folderPrompt, restoreError]);

  async function saveReport(asNew: boolean) {
    let path = reportPath;
    if (!path || asNew) {
      const chosen = await pickReportToSave(reportPath);
      if (!chosen) return;
      path = chosen.endsWith(".dvz") ? chosen : `${chosen}.dvz`;
    }
    const target = path;
    await run("Saving report", async () => {
      const finished = withoutUnfinishedFilters(report);
      const stored = await api.saveReport(target, finished);
      // A filter still waiting for a value is left out of the file but stays on screen.
      if (finished === report) setHist((h) => replace(h, stored));
      setReportPath(target);
      setReportDirty(false);
      notify(`Saved ${target}.`, "success");
    });
  }

  async function exportReport(format: string) {
    const dir = await pickFolder();
    if (!dir) return;
    await run("Exporting", async () => {
      const summary = await api.exportReport(withoutUnfinishedFilters(report), format, dir, requestValues(report.parameters, paramValues));
      const warnings = summary.warnings.length ? ` Skipped: ${summary.warnings.join("; ")}` : "";
      notify(`Wrote ${summary.files.length} file(s) to ${dir}.${warnings}`, summary.warnings.length ? "info" : "success");
    });
  }

  // Keep the window title in step with the report.
  useEffect(() => {
    document.title = `${reportDirty ? "* " : ""}${report.name} - Davilize`;
  }, [report.name, reportDirty]);

  // A dashboard has its own chart tray, so the data panel steps aside there and the canvas gets the room.
  const onDashboard = view === "report" && dashboardId !== null;
  const panelCollapsed = layout.panelCollapsed || onDashboard;


  // One strip of tabs for everything in the report: an overview, each chart, and each dashboard.
  const tabItems: TabItem[] = [
    {
      key: "all",
      label: "Overview",
      kind: "overview",
      active: view === "report" && dashboardId === null,
      select: () => {
        setDashboardId(null);
        setView("report");
      },
    },
    ...report.visuals.map(
      (v): TabItem => ({
        key: `chart-${v.id}`,
        label: v.title || v.id,
        kind: "chart",
        active: view === "builder" && draft?.id === v.id,
        select: () => openVisual(v),
      }),
    ),
    ...(draft && !savedVisual
      ? [
          {
            key: "chart-new",
            label: draft.title || "New chart",
            kind: "chart" as const,
            active: view === "builder",
            select: () => setView("builder"),
          },
        ]
      : []),
    ...(report.dashboards ?? []).map(
      (d): TabItem => ({
        key: `dashboard-${d.id}`,
        label: d.title || d.id,
        kind: "dashboard",
        active: view === "report" && dashboardId === d.id,
        select: () => {
          setDashboardId(d.id);
          setView("report");
        },
      }),
    ),
  ];
  const activeTab = tabItems.find((tab) => tab.active);
  // Keep the selected tab in view when the strip has more tabs than fit.
  const activeTabKey = activeTab?.key;
  useEffect(() => {
    if (activeTabKey) tabRefs.current[activeTabKey]?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [activeTabKey]);

  return (
    <div className="flex h-full min-h-0 flex-col bg-bg text-text">
      <a
        href="#main-content"
        className="sr-only focus:not-sr-only focus:fixed focus:left-2 focus:top-2 focus:z-50 focus:rounded-md focus:bg-surface focus:px-3 focus:py-2 focus:text-sm focus:font-medium focus:outline-2 focus:outline-accent"
      >
        Skip to main content
      </a>

      <header className="flex flex-wrap items-center gap-x-2 gap-y-1 border-b border-border bg-surface px-4 py-2">
        <h1 className="mr-1 text-base font-semibold">Davilize</h1>
        <label className="sr-only" htmlFor="report-name">
          Report name
        </label>
        <input
          id="report-name"
          value={report.name}
          onChange={(e) => {
            const name = e.target.value;
            changeReport("Rename report", (current) => ({ ...current, name }), "report-name");
          }}
          className="w-44 rounded-md border border-transparent bg-transparent px-2 py-1 text-sm hover:border-border focus-visible:border-accent focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent"
        />
        {reportDirty && <span className="text-xs text-muted">Unsaved changes</span>}
        {busy && (
          <span role="status" className="flex items-center gap-2 text-xs text-muted">
            <span className="spinner" aria-hidden="true" />
            {busy}...
            {engineStarting && " Loading the data engine (about 34 MB on the first visit only)"}
          </span>
        )}
        {/* In the chart builder the chart's own parameters sit above it; elsewhere they are here. */}
        {report.parameters.length > 0 && view !== "builder" && (
          <ParametersMenu
            parameters={report.parameters}
            values={paramValues}
            issues={paramIssues}
            onChange={(name, text) => setParamValues((current) => ({ ...current, [name]: text }))}
            onReset={() => setParamValues({})}
          />
        )}
        {/* On a phone the actions stay on one row that scrolls sideways, instead of wrapping into
            four rows; from tablet width up they wrap as before. */}
        <div
          role="toolbar"
          aria-label="Report actions"
          className="flex w-full items-center gap-2 overflow-x-auto pb-1 *:shrink-0 *:whitespace-nowrap md:ml-auto md:w-auto md:flex-wrap md:overflow-visible md:pb-0"
        >
          <FileMenu
            busy={working}
            items={[
              { label: "Open report", onSelect: openReport },
              {
                label: "Import Tableau / Power BI...",
                title: "Import a Tableau (.twb, .twbx) or Power BI (.pbit, .pbix) file",
                onSelect: () => importReport(),
              },
              ...(isWeb
                ? [
                    {
                      label: "Import Power BI folder...",
                      title: "Import a Power BI Project folder",
                      onSelect: () => importReport(true),
                    },
                  ]
                : []),
              { label: "Save as", onSelect: () => saveReport(true) },
              { label: "Refresh data", title: "Read every data source again", onSelect: refreshData },
            ]}
          />
          <span className="mx-1 h-6 w-px bg-border" aria-hidden="true" />
          <button
            type="button"
            className="flex h-8 w-8 items-center justify-center rounded-md text-muted hover:bg-surface-2 hover:text-text disabled:opacity-40 focus-visible:outline-2 focus-visible:outline-accent"
            onClick={() => stepHistory("undo")}
            disabled={!canUndo(hist)}
            aria-label="Undo"
            title={`Undo${undoLabel(hist) ? `: ${undoLabel(hist)}` : ""} (Ctrl+Z)`}
            aria-keyshortcuts="Control+Z"
          >
            <Icon name="undo" size={17} />
          </button>
          <button
            type="button"
            className="flex h-8 w-8 items-center justify-center rounded-md text-muted hover:bg-surface-2 hover:text-text disabled:opacity-40 focus-visible:outline-2 focus-visible:outline-accent"
            onClick={() => stepHistory("redo")}
            disabled={!canRedo(hist)}
            aria-label="Redo"
            title={`Redo${redoLabel(hist) ? `: ${redoLabel(hist)}` : ""} (Ctrl+Shift+Z or Ctrl+Y)`}
            aria-keyshortcuts="Control+Shift+Z Control+Y"
          >
            <Icon name="redo" size={17} />
          </button>
          <button
            type="button"
            className="flex h-8 w-8 items-center justify-center rounded-md text-muted hover:bg-surface-2 hover:text-text disabled:opacity-40 focus-visible:outline-2 focus-visible:outline-accent"
            onClick={() => setHelpOpen(true)}
            aria-label="Help and keyboard shortcuts"
            title="Help and keyboard shortcuts (?)"
            aria-keyshortcuts="Shift+/"
          >
            <Icon name="help" size={17} />
          </button>
          <span className="mx-1 h-6 w-px bg-border" aria-hidden="true" />
          <MenuButton
            menuLabel="Export as"
            align="right"
            className={`${button} inline-flex items-center gap-1.5`}
            disabled={working || report.visuals.length === 0 || paramsBlocked}
            title={
              paramsBlocked
                ? "Fix the parameter values to export"
                : report.visuals.length === 0
                  ? "Build a chart first, then export"
                  : "Export the report"
            }
            items={exportFormats(report).map((f) => ({ label: f.label, onSelect: () => void exportReport(f.value) }))}
          >
            <Icon name="download" size={15} />
            Export
            <Icon name="chevronDown" size={13} className="text-muted" />
          </MenuButton>
          <button type="button" className={primary} onClick={() => saveReport(false)} disabled={working}>
            Save
          </button>
        </div>
      </header>

      <div className="flex min-h-0 flex-1">
        {!onDashboard && (
          <nav aria-label="Panes" className="flex w-11 shrink-0 flex-col items-center gap-1 border-r border-border bg-surface py-2">
            <RailButton
              label="Fields (Ctrl+B)"
              pressed={!panelCollapsed}
              controls="data-panel"
              onClick={togglePanel}
              icon={<path d="M4 6h16M4 12h16M4 18h10" />}
            />
            {view === "builder" && draft && (
              <RailButton
                label="Chart settings"
                pressed={layout.inspectorOpen}
                controls="chart-inspector"
                onClick={toggleInspector}
                icon={
                  <>
                    <path d="M4 7h10M18 7h2M4 17h4M12 17h8" />
                    <circle cx="16" cy="7" r="2" />
                    <circle cx="10" cy="17" r="2" />
                  </>
                }
              />
            )}
          </nav>
        )}
        <aside
          id="data-panel"
          aria-label="Data panel"
          hidden={panelCollapsed}
          style={{ width: layout.panelWidth }}
          className="min-h-0 shrink-0 overflow-hidden border-r border-border bg-surface"
        >
          <DataPanel
            report={report}
            chart={draft?.chart}
            reportPath={reportPath}
            datasets={report.datasets}
            sources={report.sources}
            schemas={schemas}
            active={activeDataset}
            busy={working}
            onSelect={selectDataset}
            onAddFiles={() => addFiles()}
            onAddWeb={() => setWebDialog(true)}
            onAddFolder={isWeb && canLinkFolder() ? addFolder : undefined}
            onAddDatabase={isWeb ? undefined : () => setDatabaseDialog(true)}
            onAddField={addField}
            onSaveCalculated={saveCalculatedField}
            onDeleteCalculated={deleteCalculatedField}
            onSaveJoined={saveJoinedDataset}
            onDeleteJoined={deleteJoinedDataset}
            onCancelJoined={cancelJoinedEdit}
            onSaveParameter={saveParameter}
            onDeleteParameter={deleteParameter}
          />
        </aside>

        {!panelCollapsed && (
          <div
            role="separator"
            aria-orientation="vertical"
            aria-label="Resize data panel"
            aria-valuemin={PANEL_MIN}
            aria-valuemax={PANEL_MAX}
            aria-valuenow={layout.panelWidth}
            tabIndex={0}
            onKeyDown={onSeparatorKey}
            onPointerDown={onSeparatorPointerDown}
            onPointerMove={onSeparatorPointerMove}
            onPointerUp={onSeparatorPointerUp}
            onPointerCancel={onSeparatorPointerUp}
            className="group flex w-2 shrink-0 cursor-col-resize justify-center focus-visible:outline-2 focus-visible:outline-accent"
          >
            <span className="w-px bg-border group-hover:bg-accent group-focus-visible:bg-accent" aria-hidden="true" />
          </div>
        )}

        <main id="main-content" tabIndex={-1} className="flex min-h-0 min-w-0 flex-1 flex-col focus:outline-none">
          <div
            role="tabpanel"
            id="panel-main"
            aria-labelledby={activeTab ? `tab-${activeTab.key}` : undefined}
            className="flex min-h-0 flex-1 flex-col"
          >
            {view === "builder" ? (
              !draft ? (
                <div className="flex min-h-0 flex-1 overflow-y-auto">
                  {report.datasets.length > 0 ? (
                    <EmptyState hasData onAddFiles={() => addFiles()} />
                  ) : (
                    <Welcome
                      onOpenData={() => addFiles()}
                      onOpenReport={openReport}
                      onOpenSample={openSample}
                      onOpenStored={openReportAt}
                      busy={working}
                    />
                  )}
                </div>
              ) : (
                <div className="flex min-h-0 flex-1 flex-col overflow-y-auto min-[1000px]:flex-row min-[1000px]:overflow-hidden">
                  <aside
                    id="chart-inspector"
                    aria-label="Chart settings"
                    hidden={!layout.inspectorOpen}
                    className="order-2 flex shrink-0 flex-col gap-5 border-t border-border bg-surface p-4 min-[1000px]:order-3 min-[1000px]:w-72 min-[1000px]:overflow-y-auto min-[1000px]:border-l min-[1000px]:border-t-0"
                  >
                    <div className="flex items-center justify-between">
                      <h2 className="text-sm font-semibold text-text">Chart settings</h2>
                      <button
                        type="button"
                        onClick={toggleInspector}
                        aria-label="Close chart settings"
                        title="Close"
                        className="flex h-7 w-7 items-center justify-center rounded-md text-muted hover:bg-surface-2 hover:text-text focus-visible:outline-2 focus-visible:outline-accent"
                      >
                        <Icon name="x" size={15} />
                      </button>
                    </div>
                    <section aria-label="Marks" className="flex flex-col gap-2">
                      <MarksCard
                        visual={draft}
                        slots={slots}
                        columns={columns}
                        parameters={report.parameters}
                        onSlot={setSlot}
                        onSlotMove={moveSlot}
                        onFieldDrop={addField}
                        onChange={(patch) => updateDraft((v) => ({ ...v, ...patch }))}
                        recommended={recommendations.map((r) => r.chart)}
                      />
                    </section>
                  </aside>

                  <div className="order-1 flex min-w-0 shrink-0 flex-col gap-3 p-4 min-[1000px]:order-2 min-[1000px]:min-h-0 min-[1000px]:flex-1 min-[1000px]:overflow-y-auto">
                    <AxisShelves
                      visual={draft}
                      slots={slots}
                      columns={columns}
                      parameters={report.parameters}
                      onSlot={setSlot}
                      onSlotMove={moveSlot}
                      onFieldDrop={addField}
                      onChange={(patch) => updateDraft((v) => ({ ...v, ...patch }))}
                      onNewParameter={(param) => saveParameter(param, null)}
                    />
                    <ShelvesHint visual={draft} slots={slots} />
                    {usedParameters.length > 0 && (
                      <div className="flex items-center gap-2 rounded-md border border-border bg-surface pl-3 [&>section]:flex-1 [&>section]:border-0 [&>section]:bg-transparent [&>section]:px-0">
                        <Icon name="at" size={15} className="text-muted" />
                        <ParameterValuesBar
                          parameters={usedParameters}
                          values={paramValues}
                          issues={paramIssues}
                          onChange={(name, text) => setParamValues((current) => ({ ...current, [name]: text }))}
                          onReset={() => setParamValues({})}
                        />
                      </div>
                    )}

                    <section
                      aria-label="Chart"
                      onDragOver={(e) => {
                        if (!e.dataTransfer.types.includes(FIELD_MIME)) return;
                        e.preventDefault();
                        e.dataTransfer.dropEffect = "copy";
                        setChartDrag(true);
                      }}
                      onDragLeave={(e) => {
                        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setChartDrag(false);
                      }}
                      onDrop={(e) => {
                        setChartDrag(false);
                        const raw = e.dataTransfer.getData(FIELD_MIME);
                        if (!raw) return;
                        e.preventDefault();
                        try {
                          dropOnChart(JSON.parse(raw) as ColumnView);
                        } catch {
                          // Not one of our fields.
                        }
                      }}
                      className={`flex min-h-[320px] shrink-0 flex-col gap-2 rounded-md border bg-surface p-3 min-[1000px]:min-h-[420px] ${
                        chartDrag ? "border-accent ring-2 ring-accent/40" : "border-border"
                      }`}
                    >
                      {chartDrag && (
                        <p role="status" className="rounded-md bg-accent/10 px-2 py-1 text-sm text-text">
                          Drop to add the field to the chart. It goes to the first shelf that suits it.
                        </p>
                      )}
                      <div className="flex items-start gap-2 text-sm text-muted">
                        <div className="min-w-0 flex-1">
                          <h2 className="sr-only">{draft.title || autoTitle(draft)}</h2>
                          <input
                            id="visual-title"
                            aria-label="Chart title"
                            title="Click to rename the chart"
                            value={draft.title}
                            placeholder={autoTitle(draft)}
                            onChange={(e) => updateDraft((v) => ({ ...v, title: e.target.value }))}
                            className="w-full truncate rounded-md border border-transparent bg-transparent px-1 py-0.5 text-base font-semibold text-text placeholder:text-text hover:border-border focus:border-accent focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent"
                          />
                          {render.result && (
                            <p className="px-1 text-2xs text-muted">
                              {render.result.row_count.toLocaleString()} {render.result.row_count === 1 ? "row" : "rows"} · {draft.dataset}
                            </p>
                          )}
                        </div>
                        {render.result && !isTableSpec(render.result.spec) && (
                          <ShowTableToggle pressed={builderTable} onToggle={() => setBuilderTable((on) => !on)} />
                        )}
                        {savedVisual && (
                          <MenuButton
                            menuLabel="Chart actions"
                            ariaLabel="Chart actions"
                            title="More"
                            align="right"
                            className="flex h-7 w-7 items-center justify-center rounded-md text-muted hover:bg-surface-2 hover:text-text focus-visible:outline-2 focus-visible:outline-accent"
                            items={[
                              { label: "Duplicate chart", onSelect: () => duplicateVisual(draft) },
                              {
                                label: "Delete chart",
                                danger: true,
                                separator: true,
                                title:
                                  dashboardsWithVisual(report, draft.id).length > 0
                                    ? `Also removes it from ${dashboardsWithVisual(report, draft.id).map((d) => d.title || d.id).join(", ")}`
                                    : undefined,
                                onSelect: () => deleteVisual(draft.id),
                              },
                            ]}
                          >
                            <Icon name="more" size={18} />
                          </MenuButton>
                        )}
                        {render.loading && (
                          <>
                            <span className="spinner" aria-hidden="true" />
                            <span role="status">Running query</span>
                            <button
                              type="button"
                              className="rounded px-2 py-0.5 underline hover:text-text focus-visible:outline-2 focus-visible:outline-accent"
                              onClick={() => api.cancelQuery().catch(() => undefined)}
                            >
                              Cancel
                            </button>
                          </>
                        )}
                      </div>
                      {render.error && render.error.kind !== "cancelled" && (
                        <div role="alert" className="rounded-md bg-danger-bg px-3 py-2 text-sm text-danger">
                          <p className="font-medium">This chart couldn't be drawn.</p>
                          <p className="break-words font-mono text-xs">{render.error.message}</p>
                        </div>
                      )}
                      {render.error?.kind === "cancelled" && <p className="text-sm text-muted">The query was cancelled.</p>}
                      {!render.result && !render.error && !render.loading && !hasFields(draft) && (
                        <StartChart
                          columns={columns}
                          onPick={(idea) => updateDraft((v) => ({ ...applySlots(v, idea.slots), chart: idea.chart }))}
                        />
                      )}
                      {!render.result && !render.error && !render.loading && hasFields(draft) && (
                        <p role="status" className="text-sm text-muted">
                          {render.hint ?? "Drop fields on the shelves to draw the chart."}
                        </p>
                      )}
                      {render.result && (
                        <>
                          <CrowdedNote
                            visual={draft}
                            rows={render.result.row_count}
                            onLimit={() =>
                              updateDraft((v) => ({
                                ...v,
                                limit: 20,
                                sort: v.sort ?? (v.encodings.y ? { by: v.encodings.y, direction: "desc" } : null),
                              }))
                            }
                            onFilter={() => {
                              const field = slots.x?.field;
                              if (field) updateDraft((v) => ({ ...v, filters: [...v.filters, { field, op: "in", values: [] }] }));
                            }}
                          />
                          <ChartView spec={render.result.spec} label={render.result.title} showTable={builderTable} tall />
                          <TryCharts visual={draft} recommendations={recommendations} onPick={pickRecommendation} />
                          {render.result.notes.map((note) => (
                            <p key={note} className="text-xs text-muted">
                              {note}
                            </p>
                          ))}
                          <details className="text-xs text-muted">
                            <summary className="cursor-pointer hover:text-text">Query ({render.result.row_count} rows)</summary>
                            <pre className="mt-1 overflow-x-auto whitespace-pre-wrap rounded bg-surface-2 p-2 font-mono">{render.result.sql}</pre>
                          </details>
                        </>
                      )}
                    </section>

                    <section aria-label="Data" className="flex shrink-0 flex-col gap-2">
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          aria-expanded={dataOpen}
                          aria-controls="data-drawer"
                          onClick={() => setDataOpen((open) => !open)}
                          className="rounded-md px-2 py-1 text-sm font-medium text-muted hover:text-text focus-visible:outline-2 focus-visible:outline-accent"
                        >
                          {dataOpen ? "Hide data" : "Show data"}
                        </button>
                        {dataOpen && (
                          <div role="group" aria-label="Data views" className="flex gap-1">
                            {(["preview", "profile", "search"] as const).map((mode) => (
                              <button
                                key={mode}
                                type="button"
                                aria-pressed={bottomTab === mode}
                                onClick={() => setBottomTab(mode)}
                                className={`rounded-md px-2.5 py-1 text-xs font-medium focus-visible:outline-2 focus-visible:outline-accent ${
                                  bottomTab === mode ? "bg-accent/15" : "text-muted hover:text-text"
                                }`}
                              >
                                {mode === "preview" ? "Preview (first 500 rows)" : mode === "profile" ? "Column profile" : "Search"}
                              </button>
                            ))}
                          </div>
                        )}
                      </div>
                      {dataOpen && bottomTab === "search" && (
                        <div className="flex items-center gap-2">
                          <label htmlFor="data-search" className="text-xs text-muted">
                            Find rows with the words
                          </label>
                          <input
                            id="data-search"
                            type="search"
                            value={searchText}
                            onChange={(e) => setSearchText(e.target.value)}
                            placeholder="late delivery"
                            className="min-w-0 flex-1 rounded-md border border-border bg-surface px-2 py-1 text-sm focus-visible:outline-2 focus-visible:outline-accent"
                          />
                        </div>
                      )}
                      {dataOpen && (
                        <div id="data-drawer" className="h-72 min-h-0">
                          {bottomTab === "search" && !searchText.trim() && (
                            <p className="text-sm text-muted">
                              Searches every text column, best matches first. Words match their other forms: "deliveries" finds
                              "delivery".
                            </p>
                          )}
                          {bottomTab === "search" && table.table && table.table.rows.length === 0 && (
                            <p className="text-sm text-muted" role="status">
                              No rows have these words.
                            </p>
                          )}
                          {table.loading && (
                            <p className="flex items-center gap-2 text-sm text-muted" role="status">
                              <span className="spinner" aria-hidden="true" /> Loading
                            </p>
                          )}
                          {table.error && (
                            <p role="alert" className="text-sm text-danger">
                              {table.error.message}
                            </p>
                          )}
                          {table.table && (
                            <DataGrid
                              table={table.table}
                              label={bottomTab === "preview" ? "Data preview" : bottomTab === "profile" ? "Column profile" : "Search results"}
                            />
                          )}
                        </div>
                      )}
                    </section>
                  </div>
                </div>
              )
            ) : (
              <DashboardsPanel
                report={report}
                schemas={schemas}
                selectedId={dashboardId}
                onSelect={setDashboardId}
                onNew={createDashboard}
                onSave={saveDashboard}
                onDelete={deleteDashboard}
                values={paramValues}
                blocked={paramsBlocked}
                onOpen={openVisual}
                hideNavigation
                newDashboardId={freshDashboardId}
              >
                <ReportView
                  visuals={report.visuals}
                  parameters={report.parameters}
                  values={paramValues}
                  blocked={paramsBlocked}
                  onOpen={openVisual}
                />
              </DashboardsPanel>
            )}
          </div>

          <div className="flex items-end gap-2 border-t border-border bg-surface px-3 pt-1">
            <div role="tablist" aria-label="Charts and dashboards" className="flex min-w-0 flex-1 gap-1 overflow-x-auto">
              {tabItems.map((tab) => (
                <button
                  key={tab.key}
                  id={`tab-${tab.key}`}
                  ref={(el) => {
                    tabRefs.current[tab.key] = el;
                  }}
                  role="tab"
                  type="button"
                  aria-selected={tab.active}
                  aria-controls="panel-main"
                  tabIndex={tab.active ? 0 : -1}
                  onClick={tab.select}
                  onKeyDown={(e) => onTabKey(e, tab.key)}
                  title={tab.label}
                  className={`flex max-w-56 shrink-0 items-center gap-1.5 rounded-b-md px-3 py-1.5 text-sm font-medium focus-visible:outline-2 focus-visible:outline-accent ${
                    tab.active ? "bg-bg text-text ring-1 ring-border" : "text-muted hover:text-text"
                  }`}
                >
                  {tab.kind === "dashboard" && <DashboardGlyph />}
                  <span className="truncate">{tab.label}</span>
                </button>
              ))}
            </div>
            <div className="mb-1 flex shrink-0 items-center gap-1">
              <button
                type="button"
                className={button}
                aria-label="New chart"
                title="New chart"
                onClick={newChart}
                disabled={!draft && !activeDataset}
              >
                + Chart
              </button>
              <button
                type="button"
                className={button}
                aria-label="New dashboard"
                title="New dashboard"
                onClick={createDashboard}
                disabled={report.visuals.length === 0}
              >
                + Dashboard
              </button>
            </div>
          </div>
        </main>
      </div>

      <ToastStack toasts={toasts} onDismiss={dismissToast} />
      <HelpDialog open={helpOpen} onClose={() => setHelpOpen(false)} />
      {folderPrompt && (
        <div
          role="region"
          aria-label="Linked folder"
          className="fixed inset-x-0 bottom-4 z-40 mx-auto flex w-fit max-w-[90vw] items-center gap-3 rounded-md border border-border bg-surface px-4 py-3 text-sm shadow-lg"
        >
          <span>Your unsaved report reads the folder {folderPrompt}. Allow this page to read it again to reopen the report.</span>
          <button
            type="button"
            className="min-h-9 rounded-md bg-accent px-3 text-sm font-semibold text-accent-text hover:opacity-90 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
            onClick={() => void reconnectAndRestore()}
          >
            Reconnect folder
          </button>
          <button
            type="button"
            className="min-h-9 rounded-md border border-border px-3 text-sm hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
            onClick={() => setFolderPrompt(null)}
          >
            Discard them
          </button>
        </div>
      )}
      {restoreError && (
        <div
          role="region"
          aria-label="Unsaved report"
          className="fixed inset-x-0 bottom-4 z-40 mx-auto flex w-fit max-w-[min(90vw,52rem)] flex-wrap items-center gap-3 rounded-md border border-border bg-surface px-4 py-3 text-sm shadow-lg"
        >
          <p className="min-w-60 flex-1 break-words">
            Your unsaved report from last time could not be reopened. It is still kept here. {restoreError}
          </p>
          <button
            type="button"
            disabled={working}
            className="min-h-9 rounded-md bg-accent px-3 text-sm font-semibold text-accent-text hover:opacity-90 disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
            onClick={() => void chooseAndRestore()}
          >
            Choose its data files
          </button>
          <button
            type="button"
            disabled={working}
            className="min-h-9 rounded-md border border-border px-3 text-sm hover:bg-surface-2 disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
            onClick={() => setRestoreError(null)}
          >
            Discard it
          </button>
        </div>
      )}
      {webDialog && <WebSourceDialog onAdd={addWebSource} onClose={() => setWebDialog(false)} />}
      {databaseDialog && (
        <DatabaseDialog onConnect={connectDatabase} onAdd={addDatabaseTables} onClose={() => setDatabaseDialog(false)} />
      )}
      {asking?.error.kind === "credentials" && <CredentialDialog error={asking.error} onDone={asking.resolve} />}
      {asking?.error.kind === "sign_in" && <SignInDialog error={asking.error} onDone={asking.resolve} />}
    </div>
  );
}

/**
 * File actions as one menu: Open, Import, Save as. The menu is fixed-positioned so the phone
 * toolbar, which scrolls sideways, does not clip it. Arrow keys move, Escape closes.
 */
function FileMenu({
  busy,
  items,
}: {
  busy: boolean;
  items: { label: string; title?: string; onSelect: () => void }[];
}) {
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState({ left: 0, top: 0 });
  const wrapRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const itemRefs = useRef<(HTMLButtonElement | null)[]>([]);

  useEffect(() => {
    if (!open) return;
    itemRefs.current[0]?.focus();
    function onPointerDown(e: PointerEvent) {
      if (!wrapRef.current?.contains(e.target as Node)) setOpen(false);
    }
    document.addEventListener("pointerdown", onPointerDown);
    return () => document.removeEventListener("pointerdown", onPointerDown);
  }, [open]);

  function onKeyDown(e: ReactKeyboardEvent<HTMLDivElement>) {
    const count = items.length;
    const index = itemRefs.current.findIndex((el) => el === document.activeElement);
    let next: number | undefined;
    if (e.key === "ArrowDown") next = (index + 1) % count;
    else if (e.key === "ArrowUp") next = (index - 1 + count) % count;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = count - 1;
    else if (e.key === "Escape") {
      e.preventDefault();
      setOpen(false);
      buttonRef.current?.focus();
      return;
    } else if (e.key === "Tab") {
      setOpen(false);
      return;
    }
    if (next === undefined) return;
    e.preventDefault();
    itemRefs.current[next]?.focus();
  }

  return (
    <div ref={wrapRef} onKeyDown={open ? onKeyDown : undefined}>
      <button
        ref={buttonRef}
        type="button"
        className={button}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => {
          const rect = buttonRef.current?.getBoundingClientRect();
          if (rect) setAt({ left: rect.left, top: rect.bottom + 4 });
          setOpen((o) => !o);
        }}
      >
        File
      </button>
      {open && (
        <div
          role="menu"
          aria-label="File"
          style={{ position: "fixed", left: at.left, top: at.top }}
          className="z-30 flex min-w-60 flex-col rounded-md border border-border bg-surface p-1 shadow-lg"
        >
          {items.map((item, i) => (
            <button
              key={item.label}
              ref={(el) => {
                itemRefs.current[i] = el;
              }}
              role="menuitem"
              type="button"
              disabled={busy}
              title={item.title}
              onClick={() => {
                setOpen(false);
                item.onSelect();
              }}
              className="rounded px-3 py-1.5 text-left text-sm hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50"
            >
              {item.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/**
 * The report's parameters as one header control. The button opens a popover that holds
 * the same inputs as the parameter values bar. Escape or an outside click closes it.
 */
function ParametersMenu({
  parameters,
  values,
  issues,
  onChange,
  onReset,
}: {
  parameters: Parameter[];
  values: Record<string, string>;
  issues: Record<string, string>;
  onChange: (name: string, text: string) => void;
  onReset: () => void;
}) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const blocked = Object.keys(issues).length > 0;
  const summary = parameters.map((p) => `${p.name}: ${paramText(p, values)}`).join(", ");

  useEffect(() => {
    if (!open) return;
    function onPointerDown(e: PointerEvent) {
      if (!wrapRef.current?.contains(e.target as Node)) setOpen(false);
    }
    function onKeyDown(e: KeyboardEvent) {
      if (e.key !== "Escape") return;
      e.preventDefault();
      setOpen(false);
      buttonRef.current?.focus();
    }
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    dialogRef.current?.focus();
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  return (
    <div ref={wrapRef} className="relative flex min-w-0 items-center gap-2">
      <button
        ref={buttonRef}
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls="params-popover"
        onClick={() => setOpen((o) => !o)}
        className={`${button} ${blocked ? "border-danger" : ""}`}
      >
        Parameters ({parameters.length})
      </button>
      {blocked && <span className="text-xs font-medium text-danger">Fix values</span>}
      <span className="min-w-0 max-w-64 truncate text-xs text-muted" title={summary}>
        {summary}
      </span>
      {open && (
        <div
          id="params-popover"
          ref={dialogRef}
          role="dialog"
          aria-label="Parameter values"
          tabIndex={-1}
          className="absolute left-0 top-full z-40 mt-2 max-h-[70vh] w-[min(28rem,calc(100vw-2rem))] overflow-y-auto rounded-md border border-border bg-surface p-3 shadow-lg focus:outline-none [&>section]:border-0 [&>section]:bg-transparent [&>section]:p-0"
        >
          <ParameterValuesBar parameters={parameters} values={values} issues={issues} onChange={onChange} onReset={onReset} />
        </div>
      )}
    </div>
  );
}

function ToastStack({ toasts, onDismiss }: { toasts: Toast[]; onDismiss: (id: number) => void }) {
  return (
    <div className="pointer-events-none fixed bottom-4 right-4 z-50 flex w-96 max-w-[calc(100vw-2rem)] flex-col gap-2">
      {toasts.map((toast) => (
        <ToastItem key={toast.id} toast={toast} onDismiss={onDismiss} />
      ))}
    </div>
  );
}

/**
 * One notice. Info and success toasts go away after TOAST_MS; errors stay until dismissed.
 * The timer pauses while the pointer is over the toast or focus is inside it.
 */
function ToastItem({ toast, onDismiss }: { toast: Toast; onDismiss: (id: number) => void }) {
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const paused = hovered || focused;
  const autoDismiss = toast.tone !== "error";
  const remaining = useRef(TOAST_MS);
  const startedAt = useRef(0);

  useEffect(() => {
    if (!autoDismiss || paused) return;
    startedAt.current = Date.now();
    const timer = window.setTimeout(() => onDismiss(toast.id), remaining.current);
    return () => {
      window.clearTimeout(timer);
      remaining.current = Math.max(0, remaining.current - (Date.now() - startedAt.current));
    };
  }, [autoDismiss, paused, toast.id, onDismiss]);

  const isError = toast.tone === "error";
  return (
    <div
      role={isError ? "alert" : "status"}
      aria-live={isError ? undefined : "polite"}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onFocus={() => setFocused(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setFocused(false);
      }}
      className={`toast-enter pointer-events-auto flex items-start gap-3 rounded-md border bg-surface px-3 py-2 text-sm shadow-lg ${
        isError ? "border-danger" : "border-border"
      }`}
    >
      <p className={`min-w-0 flex-1 break-words ${isError ? "text-danger" : "text-text"}`}>{toast.text}</p>
      <button
        type="button"
        onClick={() => onDismiss(toast.id)}
        className="min-h-7 shrink-0 rounded-md px-2 text-sm font-medium text-muted hover:bg-surface-2 hover:text-text focus-visible:outline-2 focus-visible:outline-accent"
      >
        Dismiss
      </button>
    </div>
  );
}

function EmptyState({ hasData, onAddFiles }: { hasData: boolean; onAddFiles: () => void }) {
  return (
    <div className="m-auto flex max-w-md flex-col items-center gap-3 p-6 text-center">
      <h2 className="text-lg font-semibold">{hasData ? "Pick a dataset" : "Start with some data"}</h2>
      <p className="text-sm text-muted">
        {hasData
          ? "Select a dataset in the data panel to build a chart from its fields."
          : "Add a CSV, Excel, Parquet, JSON, Arrow or geographic file. The data stays on this machine."}
      </p>
      {!hasData && (
        <button type="button" className={primary} onClick={onAddFiles}>
          Add data files
        </button>
      )}
    </div>
  );
}

function ReportView({
  visuals,
  parameters,
  values,
  blocked,
  onOpen,
}: {
  visuals: Visual[];
  parameters: Parameter[];
  values: Record<string, string>;
  blocked: boolean;
  onOpen: (visual: Visual) => void;
}) {
  if (visuals.length === 0) {
    return <p className="p-6 text-sm text-muted">The report has no charts yet. Build one in the chart builder and add it to the report.</p>;
  }
  return (
    <div className="grid grid-cols-1 gap-3 overflow-y-auto p-3 xl:grid-cols-2">
      {visuals.map((visual) => (
        <VisualCard
          key={visual.id}
          visual={visual}
          parameters={parameters}
          values={values}
          blocked={blocked}
          onOpen={() => onOpen(visual)}
        />
      ))}
    </div>
  );
}

function VisualCard({
  visual,
  parameters,
  values,
  blocked,
  onOpen,
}: {
  visual: Visual;
  parameters: Parameter[];
  values: Record<string, string>;
  blocked: boolean;
  onOpen: () => void;
}) {
  const state = useRender(visual, 0, parameters, values, blocked);
  const [showTable, setShowTable] = useState(false);
  return (
    <article aria-label={visual.title || visual.id} className="flex min-w-0 flex-col gap-2 rounded-md border border-border bg-surface p-3">
      <div className="flex items-center justify-between gap-2">
        <h2 className="truncate text-sm font-semibold">{visual.title || visual.id}</h2>
        <div className="flex shrink-0 items-center gap-2">
          {visual.chart !== "table" && (
            <ShowTableToggle pressed={showTable} onToggle={() => setShowTable((on) => !on)} />
          )}
          <button type="button" onClick={onOpen} className="text-xs text-accent underline focus-visible:outline-2 focus-visible:outline-accent">
            Edit
          </button>
        </div>
      </div>
      {state.loading && (
        <p className="flex items-center gap-2 text-sm text-muted" role="status">
          <span className="spinner" aria-hidden="true" /> Running query
        </p>
      )}
      {state.error && (
        <p role="alert" className="break-words text-sm text-danger">
          {state.error.message}
        </p>
      )}
      {state.result && <ChartView spec={state.result.spec} showTable={showTable} />}
    </article>
  );
}

/** A square icon button in the left rail that shows or hides a pane. */
function RailButton({
  label,
  pressed,
  controls,
  onClick,
  icon,
}: {
  label: string;
  pressed: boolean;
  controls: string;
  onClick: () => void;
  icon: React.ReactNode;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      aria-pressed={pressed}
      aria-controls={controls}
      onClick={onClick}
      className={`flex h-8 w-8 items-center justify-center rounded-md focus-visible:outline-2 focus-visible:outline-accent ${
        pressed ? "bg-accent/15 text-accent" : "text-muted hover:bg-surface-2 hover:text-text"
      }`}
    >
      <svg aria-hidden="true" viewBox="0 0 24 24" className="h-[18px] w-[18px]" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
        {icon}
      </svg>
    </button>
  );
}
