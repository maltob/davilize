// A linked folder (Chrome and Edge): the page keeps a handle to a folder on this computer and
// reads its files from there each time, instead of a copy. Refresh then picks up files that
// changed since they were added. The handle is kept in IndexedDB so the link survives a reload;
// after a reload the browser asks once more before the page may read the folder.

/* eslint-disable @typescript-eslint/no-explicit-any */

const DB = "davilize-folder";
const STORE = "handles";
const KEY = "linked";

let handle: any | null = null;
let granted = false;
/** Names of the files at the top of the folder, as last listed. */
let names = new Set<string>();

export interface LinkedFolder {
  name: string;
  /** False after a reload, until the person allows reading it again. */
  connected: boolean;
}

export const canLinkFolder = (): boolean => typeof (window as any).showDirectoryPicker === "function";

function idb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const open = indexedDB.open(DB, 1);
    open.onupgradeneeded = () => open.result.createObjectStore(STORE);
    open.onsuccess = () => resolve(open.result);
    open.onerror = () => reject(open.error);
  });
}

async function keepHandle(value: any | null): Promise<void> {
  try {
    const db = await idb();
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(STORE, "readwrite");
      if (value) tx.objectStore(STORE).put(value, KEY);
      else tx.objectStore(STORE).delete(KEY);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
    });
    db.close();
  } catch {
    // Without IndexedDB the link lasts until the page closes.
  }
}

async function list(): Promise<void> {
  const found = new Set<string>();
  if (handle && granted) {
    for await (const entry of handle.values()) {
      if (entry.kind === "file") found.add(entry.name);
    }
  }
  names = found;
}

/** Resolves once a folder linked on an earlier visit is known (and readable, if still allowed). */
export const folderReady: Promise<void> = (async () => {
  try {
    if (typeof indexedDB === "undefined") return;
    const db = await idb();
    handle = await new Promise((resolve) => {
      const get = db.transaction(STORE).objectStore(STORE).get(KEY);
      get.onsuccess = () => resolve(get.result ?? null);
      get.onerror = () => resolve(null);
    });
    db.close();
    if (handle) {
      granted = (await handle.queryPermission({ mode: "read" })) === "granted";
      await list();
    }
  } catch {
    handle = null;
  }
})();

export function linkedFolder(): LinkedFolder | null {
  return handle ? { name: String(handle.name), connected: granted } : null;
}

/** Asks for a folder. Resolves to the names of the files in it, or null when cancelled. */
export async function linkFolder(): Promise<string[] | null> {
  let picked: any;
  try {
    picked = await (window as any).showDirectoryPicker({ id: "davilize-data", mode: "read" });
  } catch {
    return null;
  }
  handle = picked;
  granted = true;
  await keepHandle(picked);
  await list();
  return [...names].sort();
}

/** Asks the browser again for the folder linked on an earlier visit. Needs a click. */
export async function reconnectFolder(): Promise<boolean> {
  if (!handle) return false;
  granted = (await handle.requestPermission({ mode: "read" })) === "granted";
  await list();
  return granted;
}

export async function unlinkFolder(): Promise<void> {
  handle = null;
  granted = false;
  names = new Set();
  await keepHandle(null);
}

/** Lists the folder again, so files added to it since are found. */
export async function rescanFolder(): Promise<void> {
  await list();
}

export function inFolder(name: string): boolean {
  return names.has(name);
}

/** The file's current contents in the linked folder, or undefined when it is not there. */
export async function folderFile(name: string): Promise<File | undefined> {
  await folderReady;
  if (!handle || !granted || !names.has(name)) return undefined;
  try {
    return await (await handle.getFileHandle(name)).getFile();
  } catch {
    return undefined;
  }
}
