// The open report's unsaved state, kept in the origin private file system (OPFS) as you edit, so
// closing the tab or reloading does not lose work that has not been saved (downloaded) yet. It is
// kept apart from the stored data files, so it is not listed with them. Everything fails quietly:
// without OPFS (private windows, some browsers) there is simply no draft.

import type { Report } from "../types";

const FOLDER = "davilize-draft";
const FILE = "report.json";

export interface Draft {
  report: Report;
  /** The file the report was opened from or saved to, or null for a report never saved. */
  path: string | null;
  /** When the draft was written, in milliseconds since 1970. */
  savedAt: number;
}

/* eslint-disable @typescript-eslint/no-explicit-any */
async function folder(): Promise<any | null> {
  try {
    if (!navigator.storage?.getDirectory) return null;
    return await (await navigator.storage.getDirectory()).getDirectoryHandle(FOLDER, { create: true });
  } catch {
    return null;
  }
}

// Writes go one after another, so an older draft never lands after a newer one.
let queue: Promise<void> = Promise.resolve();

export function writeDraft(report: Report, path: string | null): Promise<void> {
  const text = JSON.stringify({ report, path, savedAt: Date.now() } satisfies Draft);
  queue = queue.then(async () => {
    try {
      const dir = await folder();
      const handle = await dir?.getFileHandle(FILE, { create: true });
      if (typeof handle?.createWritable !== "function") return;
      const writable = await handle.createWritable();
      await writable.write(text);
      await writable.close();
    } catch {
      // Not kept; the work is still in the page.
    }
  });
  return queue;
}

export async function readDraft(): Promise<Draft | null> {
  try {
    const dir = await folder();
    const file: File | undefined = await (await dir?.getFileHandle(FILE))?.getFile();
    if (!file) return null;
    const draft = JSON.parse(await file.text()) as Draft;
    return draft && typeof draft.report === "object" ? draft : null;
  } catch {
    return null;
  }
}

export function clearDraft(): Promise<void> {
  queue = queue.then(async () => {
    try {
      await (await folder())?.removeEntry(FILE);
    } catch {
      // Already gone.
    }
  });
  return queue;
}
