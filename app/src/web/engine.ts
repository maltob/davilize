// The browser's query engine: DuckDB-Wasm for SQL, dv-wasm (Rust) for everything else.
// It mirrors `dv_engine::Engine` plus app/src-tauri/src/service.rs, so a report behaves the
// same here as in the desktop app.


import type {
  AddedDataset,
  ColumnView,
  Dataset,
  ExportSummary,
  ImportedReport,
  Filter,
  OpenedReport,
  Parameter,
  QueryTable,
  RenderedVisual,
  Report,
  Source,
  Visual,
  WebSource,
} from "../types";
import { duck, loadExtension, preloadExtension } from "./duck";
import { family, isIdentifier, outputStem, relationBase, uniqueRelation } from "./names";
import { fetchPacked } from "./packed";
import { DESKTOP_URL, assetUrl } from "./platform";
import {
  baseName,
  databaseFileFor,
  download,
  downloadAll,
  fileEntry,
  hasFile,
  putFile,
  rawFilesUnder,
  readFile,
  smallFiles,
} from "./files";
import { apiError, unwrap, wasm } from "./wasm";

const quote = (name: string) => `"${name.replaceAll('"', '""')}"`;
const literal = (text: string) => `'${text.replaceAll("'", "''")}'`;

/** Rows a preview returns, as in the desktop app. */
const MAX_PREVIEW_ROWS = 1000;

const FILE_FORMATS: Record<string, "csv" | "parquet" | "json" | "arrow" | "xlsx" | "geo"> = {
  csv: "csv",
  parquet: "parquet",
  pq: "parquet",
  json: "json",
  jsonl: "json",
  ndjson: "json",
  arrow: "arrow",
  feather: "arrow",
  ipc: "arrow",
  xlsx: "xlsx",
  geojson: "geo",
  gpkg: "geo",
  shp: "geo",
  kml: "geo",
  fgb: "geo",
};

/** Whether a visual has a "matches" filter, whose word stems come from DuckDB's fts extension. */
function needsTextSearch(visual: Visual): boolean {
  return (visual.filters ?? []).some((f) => f.op === "matches");
}

/**
 * Whether a dataset may use IP addresses (DuckDB's inet extension): an IP join, or a query or
 * calculated field that mentions INET. Loose, as in Rust's `Dataset::needs_inet`.
 */
export function needsInet(dataset: Dataset): boolean {
  const mentions = (text: string) => /inet|<<=|>>=/i.test(text);
  return (
    (dataset.joins ?? []).some((j) => j.on.some((k) => (k.match ?? "equal") !== "equal")) ||
    mentions(dataset.sql ?? "") ||
    (dataset.calculated_fields ?? []).some((f) => mentions(f.expression))
  );
}

/** Files a Shapefile reads beside its .shp, by extension. */
const SHAPEFILE_PARTS = ["shx", "dbf", "prj", "cpg"];

/**
 * File bytes read into tables per report; files past it are read from disk by every query instead.
 * The browser gives DuckDB about 3 GB, and a CSV takes roughly its own size in memory.
 */
const LOAD_LIMIT = 1_000_000_000;
/** What a file's size is multiplied by to guess what it takes in memory (an .xlsx is compressed). */
const LOAD_WEIGHT = { csv: 1, json: 1, geo: 2, xlsx: 10 } as const;

/** How many rows of a text column are looked at (the same number as dv_sql::infer::SAMPLE_ROWS). */
const INFER_SAMPLE_ROWS = 100;
// PNG and PDF export draw charts in Rust, which has no system fonts in a browser. The site ships
// Liberation Sans (the same letter widths as Arial, which the desktop app uses), fetched once.
let fontsLoaded: Promise<void> | undefined;
function loadFonts(): Promise<void> {
  fontsLoaded ??= (async () => {
    const w = await wasm();
    for (const [file, sansSerif] of [
      ["LiberationSans-Regular.ttf", true],
      ["LiberationSans-Bold.ttf", false],
    ] as const) {
      const response = await fetch(assetUrl(`fonts/${file}`));
      if (!response.ok) throw apiError("output", `cannot load the chart font ${file}`);
      w.render_add_font(new Uint8Array(await response.arrayBuffer()), sansSerif);
    }
  })().catch((e) => {
    fontsLoaded = undefined;
    throw e;
  });
  return fontsLoaded;
}

/** True for a file source read from the web (http, https or s3) rather than a chosen file. */
export function isRemote(path: string): boolean {
  return /^(https?|s3):\/\//i.test(path);
}

/** A URL's size in bytes, or null when the server does not say. */
async function remoteSize(url: string): Promise<number | null> {
  try {
    const response = await fetch(url, { method: "HEAD" });
    const length = response.ok ? Number(response.headers.get("Content-Length")) : 0;
    return length > 0 ? length : null;
  } catch {
    return null;
  }
}

const READERS = {
  csv: "read_csv_auto",
  parquet: "read_parquet",
  json: "read_json_auto",
  xlsx: "read_xlsx",
  geo: "ST_Read",
} as const;

function toApiError(error: unknown) {
  if (typeof error === "object" && error !== null && "kind" in error && "message" in error) return error;
  const message = error instanceof Error ? error.message : String(error);
  return apiError(/interrupt|cancel/i.test(message) ? "cancelled" : "query", message);
}

/** Runs `work`, turning any failure into the app's error shape. */
export async function guard<T>(work: () => Promise<T>): Promise<T> {
  try {
    return await work();
  } catch (error) {
    throw toApiError(error);
  }
}

/* eslint-disable @typescript-eslint/no-explicit-any */
class WebEngine {
  /** Lowercase calculated-field names per dataset, to flag their columns. */
  private calculated = new Map<string, Set<string>>();
  /** Views created for the open report, dropped when another report opens. */
  private views: string[] = [];
  /** Other statements that undo what opening the report created (database schemas and their tables). */
  private cleanup: string[] = [];
  /** Names of database sources: they expose several tables, so a dataset needs SQL to pick one. */
  private databaseSources = new Set<string>();
  /** Estimated bytes per source that was read into a table, counted against LOAD_LIMIT. */
  private loaded = new Map<string, number>();

  private async run(sql: string): Promise<any> {
    const { conn } = await duck();
    return conn.query(sql);
  }

  async describe(select: string): Promise<{ name: string; type: string }[]> {
    const table = await this.run(`DESCRIBE ${select}`);
    return table.toArray().map((row: any) => ({ name: String(row.column_name), type: String(row.column_type) }));
  }

  private async describeOrNull(select: string) {
    try {
      return await this.describe(select);
    } catch {
      return null;
    }
  }

  async columns(relation: string): Promise<ColumnView[]> {
    const calc = this.calculated.get(relation) ?? new Set<string>();
    return (await this.describe(`SELECT * FROM ${quote(relation)}`)).map((c) => {
      const fam = family(c.type);
      return {
        name: c.name,
        data_type: c.type,
        family: fam,
        role: fam === "number" && !isIdentifier(c.name, c.type) ? ("measure" as const) : ("dimension" as const),
        calculated: calc.has(c.name.toLowerCase()),
      };
    });
  }

  // ---- sources and datasets ----

  async registerSource(source: Source): Promise<void> {
    if (source.type === "web") return this.registerWeb(source);
    if (source.type !== "file") return this.registerDatabase(source);
    if (isRemote(source.path)) return this.registerRemote(source.name, source.path, source.format);
    const entry = await fileEntry(source.path);
    if (!entry) {
      throw apiError("io", `file not found: ${baseName(source.path)}. Choose it again with Add data or Open.`);
    }
    const { db, conn, arrow, duckdb } = await duck();
    const view = quote(source.name);
    if (source.format === "arrow") {
      const bytes = entry instanceof File ? new Uint8Array(await entry.arrayBuffer()) : entry;
      const ipc = arrow.tableToIPC(arrow.tableFromIPC(bytes), "stream");
      const table = `${source.name}__arrow`;
      await conn.query(`DROP TABLE IF EXISTS ${quote(table)}`);
      await conn.insertArrowFromIPCStream(ipc, { name: table, create: true });
      await conn.query(`CREATE OR REPLACE VIEW ${view} AS SELECT * FROM ${quote(table)}`);
    } else {
      const name = baseName(source.path);
      // A file registered before (a refresh) is dropped first, so its new contents are read.
      await db.dropFile(name).catch(() => undefined);
      if (entry instanceof File) {
        // DuckDB reads the file in slices as the query needs them: nothing is copied into memory.
        await db.registerFileHandle(name, entry, duckdb.DuckDBDataProtocol.BROWSER_FILEREADER, true);
      } else {
        // The worker takes ownership of the buffer it is given, so hand it a copy.
        await db.registerFileBuffer(name, entry.slice());
      }
      if (source.format === "xlsx") await loadExtension("excel");
      if (source.format === "geo") {
        await loadExtension("spatial");
        // A Shapefile is several files with one name: register the parts that were chosen with it.
        if (/\.shp$/i.test(name)) {
          for (const part of SHAPEFILE_PARTS) {
            const path = source.path.replace(/\.shp$/i, `.${part}`);
            const sibling = await fileEntry(path);
            if (!sibling) continue;
            const partName = baseName(path);
            if (sibling instanceof File) {
              await db.registerFileHandle(partName, sibling, duckdb.DuckDBDataProtocol.BROWSER_FILEREADER, true);
            } else {
              await db.registerFileBuffer(partName, sibling.slice());
            }
          }
        }
      }
      const select = (await wasm()).source_select_list(source.format);
      const size = entry instanceof File ? entry.size : entry.length;
      await this.registerReader(
        source.name,
        `SELECT ${select} FROM ${READERS[source.format]}(${literal(name)})`,
        source.format,
        size,
      );
    }
    if (!this.views.includes(source.name)) this.views.push(source.name);
  }

  /**
   * Creates a source's view over `select`, which reads its file. The rows are first read into a
   * table, so the file is parsed once and not again by every chart. Parquet is left as it is
   * (DuckDB reads only the columns and row groups a query needs), and so is a file that is too
   * large for memory, or whose size is not known.
   */
  private async registerReader(
    name: string,
    select: string,
    format: keyof typeof READERS,
    size: number | null,
  ): Promise<void> {
    const table = format === "parquet" || size === null ? null : await this.load(name, select, size * LOAD_WEIGHT[format]);
    const from = table ? `SELECT * FROM ${quote(table)}` : select;
    await this.run(`CREATE OR REPLACE VIEW ${quote(name)} AS ${from}`);
    if (format === "csv") await this.refineCsvTypes(name, from, table);
  }

  /** Reads `select` into a table and returns its name, or null when it does not fit or cannot be read whole. */
  private async load(name: string, select: string, bytes: number): Promise<string | null> {
    this.loaded.delete(name);
    const used = [...this.loaded.values()].reduce((sum, n) => sum + n, 0);
    if (used + bytes > LOAD_LIMIT) return null;
    const table = `${name}__rows`;
    try {
      await this.run(`CREATE OR REPLACE TABLE ${quote(table)} AS ${select}`);
    } catch {
      // Out of memory, or a row the reader rejects: read the file per query, which reports the
      // error only for a chart that meets it.
      return null;
    }
    this.cleanup.push(`DROP TABLE IF EXISTS ${quote(table)}`);
    this.loaded.set(name, bytes);
    return table;
  }

  /**
   * A Parquet, CSV or JSON file at a URL. DuckDB-Wasm reads it over HTTP itself, Parquet in byte
   * ranges, so a query downloads only the columns and row groups it needs; CSV and JSON are read into
   * a table once. The server must allow requests from other sites (CORS).
   */
  private async registerRemote(name: string, url: string, format: string): Promise<void> {
    if (format !== "parquet" && format !== "csv" && format !== "json") {
      throw apiError("source", `source '${name}': only Parquet, CSV and JSON files can be read from a URL`);
    }
    const view = quote(name);
    try {
      const size = format === "parquet" ? null : await remoteSize(url);
      await this.registerReader(name, `SELECT * FROM ${READERS[format]}(${literal(url)})`, format, size);
      await this.describe(`SELECT * FROM ${view}`);
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      throw apiError(
        "source",
        `Cannot read ${url} for '${name}'. The server may not allow requests from a web page (CORS), or it cannot be reached; the desktop app reads any site. (${reason})`,
      );
    }
    if (!this.views.includes(name)) this.views.push(name);
  }

  /**
   * Reads text columns of a CSV as numbers or dates when their first rows say so and the whole column reads ("$1,234.50",
   * "12%", "n/a" among numbers, "Jan 5, 2025"). DuckDB has already typed everything else. The
   * rules live in dv-sql (the desktop engine uses the same ones). `select` is what the view reads;
   * when that is `table`, its columns are converted once, in place.
   */
  private async refineCsvTypes(sourceName: string, select: string, table: string | null): Promise<void> {
    const view = quote(sourceName);
    const text = (await this.describe(`SELECT * FROM ${view}`)).filter((c) => c.type === "VARCHAR").map((c) => c.name);
    if (text.length === 0) return;
    const sample = await this.run(`SELECT ${text.map(quote).join(", ")} FROM ${view} LIMIT ${INFER_SAMPLE_ROWS}`);
    const rows = sample.toArray();
    const samples = text.map((column) => ({
      column,
      values: rows.map((row: any) => (row[column] === null ? null : String(row[column]))),
    }));
    const w = await wasm();
    const { converted } = unwrap<{ converted: { column: string; part: string; expr: string; unreadable: string }[] }>(
      w.infer_types(JSON.stringify(samples)),
    );
    if (converted.length === 0) return;
    // The sample only proposes: keep a conversion only if every value in the column reads.
    const counts = await this.run(
      `SELECT ${converted.map((c, i) => `count(*) FILTER (WHERE ${c.unreadable}) AS "c${i}"`).join(", ")} FROM ${view}`,
    );
    const failures = counts.toArray()[0];
    const kept = converted.filter((_, i) => Number(failures[`c${i}`]) === 0);
    if (kept.length === 0) return;
    if (table) {
      for (const { column, expr } of kept) {
        const [type] = await this.describe(`SELECT ${expr} AS v FROM ${quote(table)}`);
        await this.run(
          `ALTER TABLE ${quote(table)} ALTER COLUMN ${quote(column)} SET DATA TYPE ${type!.type} USING ${expr}`,
        );
      }
      // The view remembers the column types it was made with.
      await this.run(`CREATE OR REPLACE VIEW ${view} AS ${select}`);
    } else {
      await this.run(
        `CREATE OR REPLACE VIEW ${view} AS SELECT * REPLACE (${kept.map((c) => c.part).join(", ")}) FROM (${select})`,
      );
    }
  }

  /** Secrets entered in this page for web sources, by connection reference. Never stored. */
  private webSecrets = new Map<string, string>();

  /** Keeps a web source's secret for as long as the page is open. */
  saveCredential(connection: string, secret: string): void {
    this.webSecrets.set(connection, secret);
  }

  forgetCredential(connection: string): void {
    this.webSecrets.delete(connection);
  }

  /**
   * A web source, fetched by the page. It works for APIs that allow requests from other sites
   * (CORS); a Microsoft sign-in needs the desktop app. Rows go through a file, as on the desktop,
   * so DuckDB infers their types the same way.
   */
  private async registerWeb(source: WebSource): Promise<void> {
    const w = await wasm();
    const format = source.format ?? "json";
    const pagingJson = JSON.stringify(source.paging ?? null);
    unwrap(w.web_check_source(source.name, source.url, format, pagingJson));
    const auth = source.auth ?? { type: "anonymous" };
    if (auth.type === "microsoft") {
      throw apiError(
        "source",
        `The web source '${source.name}' signs in with a Microsoft account, which needs the desktop app or the command line. Get them from ${DESKTOP_URL}; the report opens there unchanged.`,
      );
    }
    const connection = source.connection ?? source.name;
    const headers: Record<string, string> = {};
    let keyParam: [string, string] | null = null;
    if (auth.type !== "anonymous") {
      const secret = this.webSecrets.get(connection);
      if (!secret) {
        throw { kind: "credentials", connection, secret: auth.type, message: `The web source '${source.name}' needs a secret.` };
      }
      if (auth.type === "basic") headers.Authorization = `Basic ${btoa(secret)}`;
      if (auth.type === "bearer") headers.Authorization = `Bearer ${secret}`;
      if (auth.type === "api_key") {
        if (auth.query) keyParam = [auth.query, secret];
        else headers[auth.header || "X-API-Key"] = secret;
      }
    }
    const signed = (url: string) => {
      if (!keyParam) return url;
      const u = new URL(url);
      u.searchParams.set(keyParam[0], keyParam[1]);
      return u.toString();
    };
    let url = unwrap<{ url: string }>(w.web_first_url(source.url, pagingJson)).url;
    const rows: unknown[] = [];
    let csv = "";
    const maxPages = Math.max(1, source.max_pages ?? 100);
    for (let index = 0; index < maxPages; index++) {
      let response: Response;
      try {
        response = await fetch(signed(url), {
          headers: { Accept: format === "csv" ? "text/csv, */*;q=0.5" : "application/json", ...headers },
        });
      } catch {
        throw apiError(
          "source",
          `Cannot read the web source '${source.name}'. The site may not allow requests from a web page (CORS), or it cannot be reached; the desktop app reads any site.`,
        );
      }
      if (!response.ok) {
        const hint = response.status === 401 || response.status === 403 ? " (check the sign-in for this source)" : "";
        throw apiError("source", `Cannot read the web source '${source.name}': HTTP ${response.status}${hint}`);
      }
      const body = await response.text();
      let next: string | null;
      if (format === "json") {
        const page = unwrap<{ rows: unknown[]; next: string | null }>(
          w.web_json_page(source.url, pagingJson, body, source.rows ?? "", index),
        );
        rows.push(...page.rows);
        next = page.next;
      } else {
        const lines = body.split(/\r?\n/);
        const header = lines.shift() ?? "";
        if (!csv) csv = `${header}\n`;
        const data = lines.filter((l) => l.trim() !== "");
        if (data.length) csv += `${data.join("\n")}\n`;
        next = unwrap<{ next: string | null }>(w.web_next_url(source.url, pagingJson, data.length, index)).next;
      }
      if (!next || next === url) break;
      url = next;
    }
    const { db } = await duck();
    const file = `dv_web_${source.name}.${format === "csv" ? "csv" : "jsonl"}`;
    let text = csv;
    if (format === "json") {
      if (rows.length === 0) throw apiError("source", `Cannot read the web source '${source.name}': the response has no rows`);
      text = rows
        .map((r) => JSON.stringify(r !== null && typeof r === "object" && !Array.isArray(r) ? r : { value: r }))
        .join("\n");
    }
    await db.registerFileBuffer(file, new TextEncoder().encode(text));
    const read =
      format === "csv"
        ? `read_csv_auto(${literal(file)}, header = true)`
        : `read_json_auto(${literal(file)}, format = 'newline_delimited')`;
    const table = quote(`dv_web_${source.name}`);
    await this.run(`CREATE OR REPLACE TABLE ${table} AS SELECT * FROM ${read}`);
    await this.run(`CREATE OR REPLACE VIEW ${quote(source.name)} AS SELECT * FROM ${table}`);
    await db.dropFile(file);
  }

  /** Reads a web source and adds it, with a dataset over it. */
  async addWebSource(existingNames: string[], wanted: Source): Promise<AddedDataset> {
    const taken = new Set(existingNames);
    const name = uniqueRelation(relationBase(wanted.name), taken);
    const source: Source = { ...wanted, name: `${name}_source` };
    if (source.type === "web" && (source.auth?.type ?? "anonymous") !== "anonymous" && !source.connection) {
      source.connection = relationBase(wanted.name);
    }
    await this.registerSource(source);
    const dataset: Dataset = { name, source: source.name, sql: null, joins: [], calculated_fields: [] };
    const columns = await this.registerDataset(dataset);
    return { source, dataset, columns };
  }

  /**
   * A SQLite database source: its tables become views in a schema named after the source, as the
   * desktop engine does. The file is read by SQLite itself (in WebAssembly), and each table is
   * copied into DuckDB, so the whole database is held in memory while the report is open.
   */
  private async registerDatabase(source: Extract<Source, { type: "database" }>): Promise<void> {
    if (source.kind !== "sqlite") {
      throw apiError(
        "source",
        `The ${source.kind} source '${source.name}' needs the desktop app or the command line, because a browser cannot connect to a database server. Get them from ${DESKTOP_URL}; the report opens there unchanged.`,
      );
    }
    const file = await databaseFileFor(source.connection);
    const bytes = file ? await readFile(file) : undefined;
    if (!file || !bytes) {
      throw apiError(
        "io",
        `The source '${source.name}' reads the SQLite database for the connection '${source.connection}'. Choose a file named ${source.connection}.sqlite (or .db, .sqlite3) together with the report.`,
      );
    }
    const w = await wasm();
    const { conn } = await duck();
    const opened = unwrap<{ tables: string[] }>(w.sqlite_open(source.name, bytes));
    const schema = quote(source.name);
    try {
      await conn.query(`CREATE SCHEMA IF NOT EXISTS ${schema}`);
      this.cleanup.push(`DROP SCHEMA IF EXISTS ${schema} CASCADE`);
      for (const [index, table] of opened.tables.entries()) {
        const ipc = w.sqlite_table_ipc(source.name, table);
        const physical = quote(`__sqlite_${source.name}__${index}`);
        await conn.query(`DROP TABLE IF EXISTS ${physical}`);
        await conn.insertArrowFromIPCStream(ipc, { name: `__sqlite_${source.name}__${index}`, create: true });
        this.cleanup.push(`DROP TABLE IF EXISTS ${physical}`);
        await conn.query(`CREATE OR REPLACE VIEW ${schema}.${quote(table)} AS SELECT * FROM ${physical}`);
      }
    } finally {
      w.sqlite_close(source.name);
    }
    this.databaseSources.add(source.name);
  }

  /** Checks a calculated-field expression against the allowlist, using DuckDB's own parser. */
  async checkExpression(name: string, expression: string): Promise<void> {
    const w = await wasm();
    const parse = unwrap<{ sql: string }>(w.calc_parse_query(name, expression)).sql;
    const parsed = await this.run(parse);
    unwrap(w.calc_verify(name, String(parsed.getChildAt(0).get(0))));
  }

  /**
   * Checks a dataset's own SQL: one SELECT over the report's relations and allowed
   * functions only, so a shared report cannot read other files or reach the network.
   */
  private async checkDatasetSql(name: string, sql: string): Promise<void> {
    const w = await wasm();
    const parse = unwrap<{ sql: string }>(w.query_parse_query(name, sql)).sql;
    const parsed = await this.run(parse);
    const tables = await this.run(
      "SELECT table_name FROM information_schema.tables WHERE table_catalog = current_database() AND table_schema = 'main'",
    );
    const relations: string[] = [];
    for (let i = 0; i < tables.numRows; i++) relations.push(String(tables.getChildAt(0).get(i)));
    const verdict = w.query_verify(
      name,
      String(parsed.getChildAt(0).get(0)),
      JSON.stringify(relations),
      JSON.stringify([...this.databaseSources]),
    );
    unwrap(verdict);
  }

  /** The SELECT for a dataset, checked: joins, custom SQL, calculated fields. */
  private async datasetBody(dataset: Dataset): Promise<string> {
    const w = await wasm();
    unwrap(w.check_dataset(JSON.stringify(dataset)));
    if (needsInet(dataset)) await loadExtension("inet");
    const relations: Record<string, string[]> = {};
    const joins = dataset.joins ?? [];
    // A database source exposes several tables, so it is not one relation a dataset can read or join.
    for (const relation of [dataset.source, ...joins.map((j) => j.with)]) {
      if (!this.databaseSources.has(relation)) continue;
      if (joins.length > 0) {
        throw apiError(
          "invalid",
          `dataset '${dataset.name}' cannot use database source '${relation}' in a join: it exposes several tables; join a dataset with an sql query instead`,
        );
      }
      if (!dataset.sql) {
        throw apiError(
          "invalid",
          `dataset '${dataset.name}' needs an sql query: database source '${relation}' exposes several tables`,
        );
      }
    }
    if (dataset.sql && joins.length === 0) await this.checkDatasetSql(dataset.name, dataset.sql);
    if (joins.length > 0) {
      for (const relation of new Set([dataset.source, ...joins.map((j) => j.with)])) {
        const described = await this.describeOrNull(`SELECT * FROM ${quote(relation)}`);
        if (described) relations[relation] = described.map((c) => c.name);
      }
    }
    const base = unwrap<{ sql: string }>(w.dataset_base_sql(JSON.stringify(dataset), JSON.stringify(relations))).sql;
    const baseColumns = (await this.describe(base)).map((c) => c.name);
    const fields = dataset.calculated_fields ?? [];
    if (fields.length === 0) return base;

    const { layers } = unwrap<{ layers: { field: string; sql: string }[] }>(
      w.dataset_layers(JSON.stringify(dataset), base, JSON.stringify(baseColumns)),
    );
    for (const [index, field] of fields.entries()) {
      await this.checkExpression(field.name, field.expression);
      try {
        await this.describe(layers[index]!.sql);
      } catch (error) {
        const raw = error instanceof Error ? error.message : String(error);
        throw apiError(
          "invalid",
          `calculated field '${field.name}' cannot be evaluated on dataset '${dataset.name}': ${w.calc_friendly_reason(raw)}`,
        );
      }
    }
    return layers[layers.length - 1]!.sql;
  }

  /** Creates or replaces a dataset's view and returns its columns. A bad edit leaves the old view. */
  async registerDataset(dataset: Dataset): Promise<ColumnView[]> {
    // Any dataset may read this one: search indexes built before are stale.
    this.searchIndexes.clear();
    const body = await this.datasetBody(dataset);
    await this.run(`CREATE OR REPLACE VIEW ${quote(dataset.name)} AS ${body}`);
    this.calculated.set(dataset.name, new Set((dataset.calculated_fields ?? []).map((f) => f.name.toLowerCase())));
    if (!this.views.includes(dataset.name)) this.views.push(dataset.name);
    return this.columns(dataset.name);
  }

  /** Checks one calculated field (and the ones before it) without touching the open report. */
  async validateCalculatedField(report: Report, datasetName: string, field: string): Promise<void> {
    const target = report.datasets.find((d) => d.name === datasetName);
    if (!target) throw apiError("invalid", `unknown dataset '${datasetName}'`);
    const fields = target.calculated_fields ?? [];
    const position = fields.findIndex((f) => f.name === field);
    if (position < 0) {
      throw apiError("invalid", `calculated field '${field}' is not defined on dataset '${datasetName}'`);
    }
    await this.datasetBody({ ...target, calculated_fields: fields.slice(0, position + 1) });
  }

  /** Opens a report: drops the previous report's views, then registers sources and datasets. */
  async openReport(path: string): Promise<OpenedReport> {
    const bytes = await readFile(path);
    if (!bytes) throw apiError("io", `file not found: ${baseName(path)}`);
    return this.openReportText(new TextDecoder().decode(bytes), path);
  }

  /** Opens a report from its text (a .dvz file's contents, or a kept draft). `path` is the name it is shown under. */
  async openReportText(text: string, path: string): Promise<OpenedReport> {
    const w = await wasm();
    const report = unwrap<{ report: Report }>(w.open_report(text)).report;
    // A report that searches text gets the fts extension while the rest of it loads.
    if (report.visuals.some(needsTextSearch)) preloadExtension("fts");
    const missing: string[] = [];
    for (const source of report.sources) {
      if (source.type === "file" && !isRemote(source.path) && !hasFile(source.path)) missing.push(baseName(source.path));
      if (source.type === "database" && source.kind === "sqlite" && !(await databaseFileFor(source.connection))) {
        missing.push(`${source.connection}.sqlite`);
      }
    }
    if (missing.length > 0) {
      throw apiError(
        "io",
        `This report reads ${missing.join(", ")}. Choose the data files together with the report.`,
      );
    }
    for (const view of [...this.views].reverse()) {
      await this.run(`DROP VIEW IF EXISTS ${quote(view)} CASCADE`);
    }
    for (const statement of [...this.cleanup].reverse()) await this.run(statement);
    this.views = [];
    this.cleanup = [];
    this.loaded.clear();
    this.databaseSources.clear();
    this.calculated.clear();
    for (const source of report.sources) await this.registerSource(source);
    const datasets = [];
    for (const dataset of report.datasets) {
      datasets.push({ name: dataset.name, columns: await this.registerDataset(dataset) });
    }
    return { report, path: baseName(path), datasets };
  }

  /** Converts a Tableau or Power BI file (or project folder) to a report and opens it. */
  async importReport(path: string): Promise<ImportedReport> {
    const w = await wasm();
    w.vfs_clear();
    const folder = rawFilesUnder(path);
    const file = await readFile(path);
    if (folder.length === 0 && !file) throw apiError("io", `file not found: ${baseName(path)}`);
    // The converters look for the data files next to the file they read (they read from an
    // in-memory copy, so files over 25 MB are left out).
    for (const [name, bytes] of await smallFiles(25_000_000)) w.vfs_put(name, bytes);
    for (const [name, bytes] of folder) w.vfs_put(name, bytes);
    const result = unwrap<{ report: Report; warnings: string[]; files: string[] }>(w.interop_import(path, "imported"));
    const warnings = [...result.warnings];
    // Data files packed inside a workbook come out next to the report.
    for (const name of result.files) {
      const bytes = w.vfs_take(name);
      if (bytes) putFile(name, bytes);
    }
    w.vfs_clear();

    // The engine's calculated-field rules, as the desktop app applies them to imported formulas.
    const report = result.report;
    for (const dataset of report.datasets) {
      const kept = [];
      for (const field of dataset.calculated_fields ?? []) {
        try {
          await this.checkExpression(field.name, field.expression);
          kept.push(field);
        } catch (error) {
          const reason = (error as { message?: string }).message ?? String(error);
          warnings.push(`calculated field '${field.name}' was dropped: ${reason}`);
        }
      }
      dataset.calculated_fields = kept;
    }

    const stem = baseName(path).replace(/\.[^.]*$/, "") || "imported";
    let name = `${stem}.dvz`;
    for (let n = 2; hasFile(name); n++) name = `${stem} (${n}).dvz`;
    const text = unwrap<{ text: string }>(w.save_report(JSON.stringify(report))).text;
    putFile(name, new TextEncoder().encode(text));
    try {
      return { opened: await this.openReport(name), warnings };
    } catch (error) {
      download(name, text, "application/json");
      const reason = (error as { message?: string }).message ?? String(error);
      throw apiError(
        "invalid",
        `The file was converted and downloaded as ${name}, but it cannot be opened yet: ${reason}`,
      );
    }
  }

  async addDataFiles(existingNames: string[], paths: string[]): Promise<AddedDataset[]> {
    const taken = new Set(existingNames);
    const added: AddedDataset[] = [];
    for (const path of paths) {
      const file = baseName(path);
      const dot = file.lastIndexOf(".");
      // A Shapefile's .shx, .dbf, .prj and .cpg are read with its .shp, not on their own.
      if (dot >= 0 && SHAPEFILE_PARTS.includes(file.slice(dot + 1).toLowerCase())) continue;
      const format = dot >= 0 ? FILE_FORMATS[file.slice(dot + 1).toLowerCase()] : undefined;
      if (!format) throw apiError("invalid", `cannot infer file format from '${file}'`);
      const name = uniqueRelation(relationBase(file.slice(0, dot)), taken);
      taken.add(name);
      taken.add(`${name}_source`);
      const source: Source = { name: `${name}_source`, type: "file", path: file, format };
      await this.registerSource(source);
      const dataset: Dataset = { name, source: source.name, sql: null, joins: [], calculated_fields: [] };
      const columns = await this.registerDataset(dataset);
      added.push({ source, dataset, columns });
    }
    return added;
  }

  // ---- queries ----

  /** A query's result as text cells, cast by DuckDB so dates and decimals read as in the desktop app. */
  private async textTable(select: string): Promise<QueryTable> {
    const columns = await this.describe(select);
    const casted = columns.map((c) => `CAST(${quote(c.name)} AS VARCHAR) AS ${quote(c.name)}`).join(", ");
    const table = await this.run(`SELECT ${casted} FROM (${select})`);
    const rows = table
      .toArray()
      .map((row: any) => columns.map((c) => (row[c.name] === null ? null : String(row[c.name]))));
    return { columns: columns.map((c) => ({ name: c.name, data_type: c.type })), rows };
  }

  /** One column as text cells (blank for NULL), the way the .pbix writer reads calculated values. */
  private async columnText(dataset: string, column: string): Promise<string[]> {
    const table = await this.run(`SELECT CAST(${quote(column)} AS VARCHAR) AS v FROM ${quote(dataset)}`);
    return table.toArray().map((row: any) => (row.v === null ? "" : String(row.v)));
  }

  previewDataset(dataset: string, limit: number): Promise<QueryTable> {
    const capped = Math.min(Math.max(Math.trunc(limit), 1), MAX_PREVIEW_ROWS);
    return this.textTable(`SELECT * FROM ${quote(dataset)} LIMIT ${capped}`);
  }

  /** Datasets with a current full-text search index; cleared when any dataset is registered. */
  private searchIndexes = new Set<string>();

  /** The rows of a dataset matching `query` across its text columns, best first, with a score. */
  async searchDataset(dataset: string, query: string, limit: number): Promise<QueryTable> {
    const w = await wasm();
    await loadExtension("fts");
    if (!this.searchIndexes.has(dataset)) {
      const columns = await this.describe(`SELECT * FROM ${quote(dataset)}`);
      const text = columns.filter((c) => w.search_is_text_type(c.type)).map((c) => c.name);
      if (text.length === 0) throw apiError("invalid", `dataset '${dataset}' has no text columns to search`);
      const index = unwrap<{ statements: string[] }>(w.search_index_sql(dataset, JSON.stringify(text)));
      for (const statement of index.statements) {
        await this.run(statement);
      }
      this.searchIndexes.add(dataset);
    }
    const capped = Math.min(Math.max(Math.trunc(limit), 1), MAX_PREVIEW_ROWS);
    return this.textTable(w.search_query_sql(dataset, query, capped));
  }

  /** The most common values of a column that contain `text`, with their number of rows. */
  async columnValues(dataset: string, column: string, text: string, limit: number): Promise<QueryTable> {
    return this.textTable((await wasm()).column_values_sql(dataset, column, text, limit));
  }

  profileDataset(dataset: string): Promise<QueryTable> {
    return this.textTable(`SELECT * FROM (SUMMARIZE ${quote(dataset)})`);
  }

  /**
   * An interactive report: one HTML page with the report and its data, which opens in a browser
   * on this same engine. It loads the engine from the Davilize site, or with `offline` carries it.
   */
  private async interactiveReport(report: Report, offline: boolean): Promise<Uint8Array> {
    const w = await wasm();
    const plan = unwrap<{ report: Report; tables: { name: string; sql: string }[] }>(w.interactive_plan(JSON.stringify(report)));
    const join = (parts: Uint8Array[]) => {
      const joined = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
      let offset = 0;
      for (const p of parts) {
        joined.set(p, offset);
        offset += p.length;
      }
      return { joined, lengths: JSON.stringify(parts.map((p) => p.length)) };
    };
    const tables: Uint8Array[] = [];
    for (const table of plan.tables) tables.push(await this.ipc(table.sql));
    const data = join(tables);
    let assets = join([]);
    if (offline) {
      const parts: Uint8Array[] = [];
      for (const path of INTERACTIVE_ASSETS) {
        if (path.endsWith("/duckdb.wasm")) {
          parts.push(await fetchPacked(assetUrl(path)));
          continue;
        }
        const response = await fetch(assetUrl(path));
        if (!response.ok) throw apiError("output", `cannot read ${path} for the offline report (HTTP ${response.status})`);
        parts.push(new Uint8Array(await response.arrayBuffer()));
      }
      assets = join(parts);
    }
    const html = unwrap<{ html: string }>(
      w.interactive_page(
        JSON.stringify(plan.report),
        JSON.stringify(plan.tables.map((t) => t.name)),
        data.joined,
        data.lengths,
        offline ? undefined : INTERACTIVE_SITE,
        assets.joined,
        assets.lengths,
      ),
    ).html;
    return new TextEncoder().encode(html);
  }

  private async ipc(sql: string): Promise<Uint8Array> {
    const { arrow } = await duck();
    return arrow.tableToIPC(await this.run(sql), "stream");
  }

  async renderVisual(
    visual: Visual,
    parameters: Parameter[],
    values: Record<string, string>,
    filters?: Filter[],
  ): Promise<RenderedVisual> {
    const w = await wasm();
    // Column names are only needed to place a dashboard's shared filters.
    const columns = filters ? (await this.describe(`SELECT * FROM ${quote(visual.dataset)}`)).map((c) => c.name) : [];
    const compiled = unwrap<{ sql: string; visual: Visual }>(
      w.compile_visual(
        JSON.stringify(visual),
        JSON.stringify(parameters),
        JSON.stringify(values),
        filters ? JSON.stringify(filters) : "",
        JSON.stringify(columns),
      ),
    );
    if (needsTextSearch(compiled.visual)) await loadExtension("fts");
    const rendered = unwrap<Omit<RenderedVisual, "sql">>(
      w.prepare_visual(JSON.stringify(compiled.visual), await this.ipc(compiled.sql)),
    );
    return { ...rendered, sql: compiled.sql };
  }

  async cancel(): Promise<void> {
    const { conn } = await duck();
    await conn.cancelSent();
  }

  // ---- export ----

  async exportReport(report: Report, format: string, values: Record<string, string>): Promise<ExportSummary> {
    const w = await wasm();
    const stem = outputStem(report.name);
    const columns: Record<string, string[]> = {};
    for (const dataset of report.datasets) {
      columns[dataset.name] = (await this.describe(`SELECT * FROM ${quote(dataset.name)}`)).map((c) => c.name);
    }
    const plan = unwrap<{ items: { key: string; visual: Visual; sql: string }[] }>(
      w.export_plan(JSON.stringify(report), JSON.stringify(values), JSON.stringify(columns), format === "html"),
    ).items;
    if (plan.some((item) => needsTextSearch(item.visual))) await loadExtension("fts");

    const files: { name: string; bytes: Uint8Array }[] = [];
    const results = async () => {
      const parts: Uint8Array[] = [];
      for (const item of plan) parts.push(await this.ipc(item.sql));
      const joined = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
      let offset = 0;
      for (const p of parts) {
        joined.set(p, offset);
        offset += p.length;
      }
      return { joined, lengths: JSON.stringify(parts.map((p) => p.length)) };
    };

    if (format === "interactive" || format === "interactive-offline") {
      files.push({ name: `${stem}.html`, bytes: await this.interactiveReport(report, format === "interactive-offline") });
    } else if (format === "html") {
      const { joined, lengths } = await results();
      const html = unwrap<{ html: string }>(
        w.export_html(JSON.stringify(report), JSON.stringify(values), JSON.stringify(columns), joined, lengths),
      ).html;
      files.push({ name: `${stem}.html`, bytes: new TextEncoder().encode(html) });
    } else if (format === "xlsx") {
      const { joined, lengths } = await results();
      const visuals = JSON.stringify(plan.map((p) => p.visual));
      const bytes = w.export_xlsx(visuals, joined, lengths);
      if (bytes.length === 0) {
        throw apiError("output", w.xlsx_error(visuals, joined, lengths) || "cannot write the workbook");
      }
      files.push({ name: `${stem}.xlsx`, bytes });
    } else if (format === "csv") {
      const { db } = await duck();
      for (const item of plan) {
        const name = `${item.visual.id}.csv`;
        await this.run(`COPY (${item.sql}) TO ${literal(name)} (HEADER, DELIMITER ',')`);
        const bytes: Uint8Array = await db.copyFileToBuffer(name);
        await db.dropFile(name);
        files.push({ name, bytes });
      }
    } else if (format === "png" || format === "pdf") {
      // The same renderer as the desktop app and the CLI, so a PNG or PDF looks the same
      // everywhere: one file per chart.
      await loadFonts();
      for (const item of plan) {
        const visual = JSON.stringify(item.visual);
        const ipc = await this.ipc(item.sql);
        const bytes = w.export_graphic(visual, ipc, format);
        if (bytes.length === 0) {
          throw apiError("output", w.graphic_error(visual, ipc, format) || "cannot draw the chart");
        }
        files.push({ name: `${item.visual.id}.${format}`, bytes });
      }
    } else if (format === "pbix") {
      w.vfs_clear();
      for (const source of report.sources) {
        const data = source.type === "file" ? await readFile(source.path) : undefined;
        if (source.type === "file" && data) w.vfs_put(baseName(source.path), data);
      }
      await this.writeSnapshots(report, format, `${stem}.pbix`);
      // A .pbix stores data. The engine supplies what Rust cannot compute itself: the values
      // of calculated columns, and every column of a custom-SQL dataset (kept as a snapshot).
      const values: Record<string, Record<string, string[]>> = {};
      const described: Record<string, [string, string][]> = {};
      for (const dataset of report.datasets) {
        const cols = await this.describe(`SELECT * FROM ${quote(dataset.name)}`);
        described[dataset.name] = cols.map((c) => [c.name, c.type]);
        const calculated = new Set((dataset.calculated_fields ?? []).map((f) => f.name));
        for (const c of cols) {
          if (!dataset.sql && !calculated.has(c.name)) continue;
          values[dataset.name] ??= {};
          values[dataset.name]![c.name] = await this.columnText(dataset.name, c.name);
        }
      }
      const out = `${stem}.pbix`;
      const written = unwrap<{ files: string[]; warnings: string[] }>(
        w.interop_export_pbix(JSON.stringify(report), out, JSON.stringify(values), JSON.stringify(described)),
      );
      for (const name of written.files) {
        const bytes = w.vfs_take(name);
        if (bytes) files.push({ name, bytes });
      }
      w.vfs_clear();
      return { files: downloadAll(`${stem}-pbix.zip`, files), warnings: written.warnings };
    } else if (["twb", "twbx", "pbit", "pbip"].includes(format)) {
      w.vfs_clear();
      // Workbooks pack their data, and Power BI models read column types from it.
      for (const source of report.sources) {
        const data = source.type === "file" ? await readFile(source.path) : undefined;
        if (source.type === "file" && data) w.vfs_put(baseName(source.path), data);
      }
      const out = format === "pbip" ? `${stem}_pbip` : `${stem}.${format}`;
      await this.writeSnapshots(report, format, out);
      const written = unwrap<{ files: string[]; warnings: string[] }>(
        w.interop_export(JSON.stringify(report), format, out),
      );
      for (const name of written.files) {
        const bytes = w.vfs_take(name);
        if (bytes) files.push({ name, bytes });
      }
      w.vfs_clear();
      const names = downloadAll(`${stem}-${format}.zip`, files);
      return { files: names, warnings: written.warnings };
    } else {
      throw apiError(
        "invalid",
        `The ${format} format needs the desktop app or the CLI. The web page writes HTML, Excel, CSV, PNG, PDF, and Tableau and Power BI files.`,
      );
    }
    const written = downloadAll(`${stem}-${format}.zip`, files);
    return { files: written, warnings: [] };
  }

  /**
   * Writes the datasets Power BI and Tableau cannot rebuild (custom SQL, IP lookups) as CSV files
   * in the export store, where the export reads them and ships them beside its file.
   */
  private async writeSnapshots(report: Report, format: string, out: string): Promise<void> {
    const w = await wasm();
    const { snapshots } = unwrap<{ snapshots: { dataset: string; exclude: string[]; path: string }[] }>(
      w.interop_snapshots(JSON.stringify(report), format, out),
    );
    if (snapshots.length === 0) return;
    const { db } = await duck();
    for (const snapshot of snapshots) {
      const select = snapshot.exclude.length ? `* EXCLUDE (${snapshot.exclude.map(quote).join(", ")})` : "*";
      const name = `dv_snapshot_${snapshot.dataset}.csv`;
      await this.run(`COPY (SELECT ${select} FROM ${quote(snapshot.dataset)}) TO ${literal(name)} (HEADER, DELIMITER ',')`);
      const bytes: Uint8Array = await db.copyFileToBuffer(name);
      await db.dropFile(name);
      w.vfs_put(snapshot.path, bytes);
    }
  }

  /** Puts the bundled sample report and its data in the file store. */
  async createSample(): Promise<string> {
    for (const name of ["sample.csv", "sample.dvz"]) {
      const response = await fetch(assetUrl(`examples/${name}`));
      if (!response.ok) throw apiError("io", `cannot load the sample (${name})`);
      putFile(name, new Uint8Array(await response.arrayBuffer()));
    }
    return "sample.dvz";
  }
}

/** Where an interactive report loads the engine from. */
const INTERACTIVE_SITE = "https://maltob.github.io/davilize/";

/** The engine files an offline interactive report carries, in dv_render::interactive::INLINE_ASSETS order. */
const INTERACTIVE_ASSETS = [
  "viewer/viewer.js",
  "viewer/viewer.css",
  "viewer/duckdb.wasm",
  "viewer/duckdb-worker.js",
  "pkg/dv_wasm.js",
  "pkg/dv_wasm_bg.wasm",
];

export const engine = new WebEngine();
