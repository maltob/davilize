// DuckDB-Wasm, served with the app (no CDN), so the page works offline once it is cached by the
// service worker. Only the "eh" build is shipped: every current browser supports WebAssembly
// exceptions. The library loads on first use, in its own chunk.

import engine from "@duckdb/duckdb-wasm/dist/duckdb-eh.wasm?url";
import worker from "@duckdb/duckdb-wasm/dist/duckdb-browser-eh.worker.js?url";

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
      const db = new duckdb.AsyncDuckDB(new duckdb.ConsoleLogger(duckdb.LogLevel.WARNING), new Worker(worker));
      await db.instantiate(engine);
      const conn = await db.connect();
      // Extensions DuckDB loads on demand (json, for json_serialize_sql in the SQL checks) come
      // from this site, not extensions.duckdb.org: the page makes no requests to other sites and
      // works offline. The files live in public/duckdb-extensions/<version>/wasm_eh/, copied from
      // extensions.duckdb.org; when @duckdb/duckdb-wasm moves to a new DuckDB version, add that
      // version's folder (the e2e test "the page makes no requests to other sites" catches a miss).
      const repository = new URL("duckdb-extensions", document.baseURI).href;
      await conn.query(`SET custom_extension_repository = '${repository.replace(/'/g, "''")}'`);
      return { db, conn, arrow, duckdb };
    })().finally(() => setEngineStarting(false));
  }
  return loading;
}
