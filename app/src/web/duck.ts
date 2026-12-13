// DuckDB-Wasm, served with the app (no CDN), so the page works offline once it is cached by the
// service worker. There are two builds. "base" has no threads and runs in every current browser.
// "threads" runs queries on several cores, and needs the page to be cross-origin isolated: served
// with the COOP and COEP headers, which the service worker adds where the host does not (so from
// the second visit). The library loads on first use, in its own chunk.

import engine from "@duckdb/duckdb-wasm/dist/duckdb-base.wasm?url";
import worker from "@duckdb/duckdb-wasm/dist/duckdb-browser-base.worker.js?url";
import threadsEngine from "@duckdb/duckdb-wasm/dist/duckdb-threads.wasm?url";
import threadsWorker from "@duckdb/duckdb-wasm/dist/duckdb-browser-threads.worker.js?url";
import threadsPthread from "@duckdb/duckdb-wasm/dist/duckdb-browser-threads.pthread.worker.js?url";

import { unpackedUrl } from "./packed";
import { viewerAssets } from "./platform";
import { setEngineStarting } from "./status";

/* eslint-disable @typescript-eslint/no-explicit-any */
export interface Duck {
  db: any;
  conn: any;
  arrow: any;
  duckdb: any;
}

let loading: Promise<Duck> | undefined;
export function duck(): Promise<Duck> {
  if (!loading) {
    setEngineStarting(true);
    loading = (async () => {
      const [duckdb, arrow]: any[] = await Promise.all([import("@duckdb/duckdb-wasm"), import("apache-arrow")]);
      const given = viewerAssets();
      const start = async (workerUrl: string, engineUrl: string, pthreadUrl?: string) => {
        const unpacked = await unpackedUrl(engineUrl);
        const thread = startWorker(workerUrl);
        try {
          const started = new duckdb.AsyncDuckDB(new duckdb.ConsoleLogger(duckdb.LogLevel.WARNING), thread);
          await started.instantiate(unpacked, pthreadUrl);
          return started;
        } catch (error) {
          thread.terminate();
          throw error;
        } finally {
          URL.revokeObjectURL(unpacked);
        }
      };
      const base = () => start(given?.files["duckdb-worker.js"] ?? worker, given?.files["duckdb.wasm"] ?? engine);
      const db = !given && (await threadsAvailable()) ? await startThreads(start).catch(base) : await base();
      const conn = await db.connect();
      // Extensions (json, parquet, excel, icu, fts, spatial) come from this site, not
      // extensions.duckdb.org: the page makes no requests to other sites and works offline. The
      // build puts them in public/duckdb-extensions/<version>/, per engine build (see
      // scripts/duckdb-extensions.txt, which also says which ones the first visit stores).
      const repository = given ? given.extensions : new URL("duckdb-extensions", document.baseURI).href;
      extensionRepository = repository;
      if (repository) await conn.query(`SET custom_extension_repository = '${repository.replace(/'/g, "''")}'`);
      // Time zones, in UTC as on the desktop, so a report gives the same result everywhere.
      try {
        await conn.query("LOAD icu");
        await conn.query("SET TimeZone = 'UTC'");
      } catch {
        // Without ICU everything else works; TIMESTAMPTZ values show in UTC anyway.
      }
      return { db, conn, arrow, duckdb };
    })().finally(() => setEngineStarting(false));
  }
  return loading;
}

/**
 * Whether the engine with threads can run: the browser allows it on this page, and its files can
 * be had. Offline they cannot until the service worker has stored them, which it does last for
 * the worker script checked here.
 */
async function threadsAvailable(): Promise<boolean> {
  if (!globalThis.crossOriginIsolated || typeof SharedArrayBuffer === "undefined") return false;
  if ((navigator.hardwareConcurrency ?? 1) < 2) return false;
  try {
    return (await fetch(threadsWorker, { cache: "no-store" })).ok;
  } catch {
    return false;
  }
}

/** Starts the engine with threads, and asks the service worker to keep its files for offline use. */
async function startThreads(start: (worker: string, engine: string, pthread: string) => Promise<any>): Promise<any> {
  const absolute = (url: string) => new URL(url, document.baseURI).href;
  // The threads are started from inside the worker, so their script needs a full address.
  const db = await start(threadsWorker, threadsEngine, absolute(threadsPthread));
  navigator.serviceWorker?.controller?.postMessage({ type: "KEEP_THREADS" });
  return db;
}

/** Where the extensions are, or null when the page carries none. */
let extensionRepository: string | null = null;

/** The folder DuckDB looks in below the extension repository: its version and platform. */
async function extensionPath(conn: any): Promise<string> {
  const [row] = (await conn.query("SELECT v.library_version AS v, p.platform AS p FROM pragma_version() v, pragma_platform() p")).toArray();
  return `${row.v}/${row.p}`;
}

/**
 * Loads an extension the site stores packed. DuckDB fetches an extension by address and names it
 * after the last part, so the unpacked copy's address gets the file name as its fragment.
 */
async function loadPacked(conn: any, name: string): Promise<void> {
  if (!extensionRepository) throw new Error(`this page does not carry the ${name} extension`);
  const file = `${name}.duckdb_extension.wasm`;
  const unpacked = await unpackedUrl(`${extensionRepository}/${await extensionPath(conn)}/${file}`);
  try {
    await conn.query(`LOAD '${unpacked}#/${file}'`);
  } finally {
    URL.revokeObjectURL(unpacked);
  }
}

const extensions = new Map<string, Promise<void>>();

/**
 * Loads a DuckDB extension once, from this site. Large ones (fts, spatial) are only fetched here,
 * the first time a report needs them; the service worker then keeps them for offline use.
 */
export function loadExtension(name: "excel" | "fts" | "inet" | "spatial"): Promise<void> {
  let loaded = extensions.get(name);
  if (!loaded) {
    loaded = (async () => {
      const { conn } = await duck();
      if (name === "spatial") return loadPacked(conn, name);
      try {
        await conn.query(`LOAD ${name}`);
      } catch {
        await conn.query(`INSTALL ${name}`);
        await conn.query(`LOAD ${name}`);
      }
    })();
    loaded.catch(() => extensions.delete(name));
    extensions.set(name, loaded);
  }
  return loaded;
}

/**
 * Starts loading an extension without waiting for it, when the page is idle, so it is ready by
 * the time it is used. Failures are left for the real use to report.
 */
export function preloadExtension(name: "fts" | "spatial"): void {
  const start = () => void loadExtension(name).catch(() => undefined);
  if ("requestIdleCallback" in window) window.requestIdleCallback(start, { timeout: 5000 });
  else setTimeout(start, 1000);
}

/**
 * A worker from `url`. A page may only start workers from its own origin, so a worker on another
 * site (an interactive report loading the engine from the Davilize site) starts from a small
 * same-origin script that imports it.
 */
function startWorker(url: string): Worker {
  const absolute = new URL(url, document.baseURI);
  if (absolute.protocol === "blob:" || absolute.origin === location.origin) return new Worker(absolute.href);
  const shim = new Blob([`importScripts(${JSON.stringify(absolute.href)});`], { type: "text/javascript" });
  return new Worker(URL.createObjectURL(shim));
}
