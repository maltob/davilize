// DuckDB-Wasm, served with the app (no CDN), so the page works offline once it is cached by the
// service worker. Only the "base" build is shipped (WebAssembly exceptions, no threads): every
// current browser supports it, and the threads build needs cross-origin isolation. The library loads on first use, in its own chunk.

import engine from "@duckdb/duckdb-wasm/dist/duckdb-base.wasm?url";
import worker from "@duckdb/duckdb-wasm/dist/duckdb-browser-base.worker.js?url";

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
      const db = new duckdb.AsyncDuckDB(new duckdb.ConsoleLogger(duckdb.LogLevel.WARNING), startWorker(given?.files["duckdb-worker.js"] ?? worker));
      await db.instantiate(given?.files["duckdb.wasm"] ?? engine);
      const conn = await db.connect();
      // Extensions (json, parquet, excel, icu, fts, spatial) come from this site, not
      // extensions.duckdb.org: the page makes no requests to other sites and works offline. The
      // build puts them in public/duckdb-extensions/<version>/wasm_eh/ (see
      // scripts/duckdb-extensions.txt, which also says which ones the first visit stores).
      const repository = given ? given.extensions : new URL("duckdb-extensions", document.baseURI).href;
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
