// The web page's version of `api` in ../api.ts: same functions, backed by the browser engine.

import type { AddedDataset, ConnectedDatabase, SavedConnection, Dataset, Filter, ImportedReport, Parameter, Report, SignInCode, Source, Visual } from "../types";
import { engine, guard } from "./engine";
import { clearDraft, readDraft, writeDraft } from "./draft";
import { download, filesReady, putFile } from "./files";
import { linkedFolder, rescanFolder } from "./folder";
import { unwrap, wasm } from "./wasm";

let queue: Promise<unknown> = Promise.resolve();

/**
 * Runs `work` once everything queued before it has finished. Reading files in and opening a
 * report both register files and views under the same names, and a large file takes a while, so
 * one must not drop what the other is about to read.
 */
function inTurn<T>(work: () => Promise<T>): Promise<T> {
  const result = queue.then(() => guard(work));
  queue = result.catch(() => undefined);
  return result;
}

export const webApi = {
  addDataFiles: (existingNames: string[], paths: string[]) =>
    inTurn(() => engine.addDataFiles(existingNames, paths)),
  openReport: (path: string) => inTurn(() => engine.openReport(path)),
  importReport: (path: string): Promise<ImportedReport> => inTurn(() => engine.importReport(path)),
  saveReport: (path: string, report: Report) =>
    guard(async () => {
      const w = await wasm();
      const text = unwrap<{ text: string }>(w.save_report(JSON.stringify(report))).text;
      download(path, text, "application/json");
      // Keep a copy in this browser too, so it can be reopened without choosing it again.
      putFile(path, new TextEncoder().encode(text));
      return JSON.parse(text) as Report;
    }),
  previewDataset: (dataset: string, limit: number) => guard(() => engine.previewDataset(dataset, limit)),
  searchDataset: (dataset: string, query: string, limit: number) =>
    guard(() => engine.searchDataset(dataset, query, limit)),
  columnValues: (dataset: string, column: string, text: string, limit: number) =>
    guard(() => engine.columnValues(dataset, column, text, limit)),
  profileDataset: (dataset: string) => guard(() => engine.profileDataset(dataset)),
  renderVisual: (visual: Visual, parameters: Parameter[], values: Record<string, string>) =>
    guard(() => engine.renderVisual(visual, parameters, values)),
  renderDashboardVisual: (visual: Visual, filters: Filter[], parameters: Parameter[], values: Record<string, string>) =>
    guard(() => engine.renderVisual(visual, parameters, values, filters)),
  exportReport: (report: Report, format: string, _dir: string, values: Record<string, string>) =>
    guard(() => engine.exportReport(report, format, values)),
  validateCalculatedField: (report: Report, _reportPath: string | null, dataset: string, field: string) =>
    guard(() => engine.validateCalculatedField(report, dataset, field)),
  registerCalculatedFields: (dataset: Dataset) => inTurn(() => engine.registerDataset(dataset)),
  registerDataset: (dataset: Dataset) => inTurn(() => engine.registerDataset(dataset)),
  cancelQuery: () => guard(() => engine.cancel()),
  createSampleReport: () => guard(() => engine.createSample()),
  refreshReport: (report: Report, path: string | null) =>
    inTurn(async () => {
      await rescanFolder();
      return engine.openReportText(JSON.stringify(report), path ?? "Untitled report");
    }),
  addWebSource: (existingNames: string[], source: Source) => inTurn(() => engine.addWebSource(existingNames, source)),
  connectDatabase: (): Promise<ConnectedDatabase> =>
    Promise.reject({ kind: "source", message: "Connecting to a database needs the desktop app." }),
  databaseConnections: async (): Promise<SavedConnection[]> => [],
  addDatabaseTables: (): Promise<AddedDataset[]> =>
    Promise.reject({ kind: "source", message: "Connecting to a database needs the desktop app." }),
  saveCredential: async (connection: string, secret: string) => engine.saveCredential(connection, secret),
  forgetCredential: async (connection: string) => engine.forgetCredential(connection),
  startMicrosoftSignIn: (): Promise<SignInCode> =>
    Promise.reject({ kind: "source", message: "Signing in with a Microsoft account needs the desktop app." }),
  finishMicrosoftSignIn: async () => undefined,
  cancelMicrosoftSignIn: async () => undefined,
};

/**
 * Reopens the report kept by the draft autosave, with its data files. Resolves to null when there
 * is no draft. A draft that cannot be opened (its data files are missing) is kept, so it can be
 * tried again. `onFound` is called before the work starts, which takes a while with large files.
 */
export async function restoreDraft(onFound: () => void): Promise<
  { opened: Awaited<ReturnType<typeof engine.openReportText>>; path: string | null } | { folder: string } | null
> {
  const draft = await readDraft();
  if (!draft) return null;
  await filesReady;
  // The browser asks again after a reload before the page may read a linked folder. Keep the
  // draft until it is allowed, rather than throwing it away for missing files.
  const folder = linkedFolder();
  if (folder && !folder.connected && draft.report.sources.some((s) => s.type === "file")) {
    return { folder: folder.name };
  }
  onFound();
  const opened = await inTurn(() =>
    engine.openReportText(JSON.stringify(draft.report), draft.path ?? "Untitled report"),
  );
  return { opened, path: draft.path };
}

export { clearDraft, writeDraft };
