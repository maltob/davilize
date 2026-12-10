// Dialogs for connected data: adding a web source, entering a connection's secret, and
// signing in with a Microsoft account.
import { useEffect, useRef, useState, type ReactNode } from "react";

import { api, toApiError } from "../api";
import type { ApiError, ConnectedDatabase, DatabaseSource, DbKind, Paging, SavedConnection, SignInCode, Source, WebAuth, WebSource } from "../types";
import { isWeb } from "../web/platform";

const control =
  "min-h-8 w-full rounded-md border border-border bg-surface px-2 py-1 text-sm text-text focus-visible:outline-2 focus-visible:outline-accent";
const button =
  "min-h-9 rounded-md border border-border px-3 text-sm hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent disabled:opacity-60";
const primary =
  "min-h-9 rounded-md bg-accent px-3 text-sm font-semibold text-accent-text hover:opacity-90 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent disabled:opacity-60";
const label = "text-xs font-semibold text-muted";

/** A native modal: focus is trapped, Escape closes it, and focus returns to the opener. */
function Modal({ title, id, onClose, children }: { title: string; id: string; onClose(): void; children: ReactNode }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const opener = useRef<HTMLElement | null>(null);
  useEffect(() => {
    opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    dialog.current?.showModal();
    return () => {
      const previous = opener.current;
      if (previous && previous.isConnected) previous.focus();
    };
  }, []);
  return (
    <dialog
      ref={dialog}
      aria-labelledby={id}
      onClose={onClose}
      className="m-auto max-h-[calc(100dvh-2rem)] w-[min(34rem,calc(100vw-2rem))] overflow-y-auto rounded-lg border border-border bg-surface p-0 text-text shadow-xl backdrop:bg-black/40"
    >
      <div className="flex flex-col gap-4 p-5">
        <h2 id={id} className="text-lg font-semibold">
          {title}
        </h2>
        {children}
      </div>
    </dialog>
  );
}

function Field({ id, text, hint, children }: { id: string; text: string; hint?: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1">
      <label htmlFor={id} className={label}>
        {text}
      </label>
      {children}
      {hint && <p className="text-xs text-muted">{hint}</p>}
    </div>
  );
}

type AuthChoice = WebAuth["type"];
type PagingChoice = "none" | Paging["type"];

/** Microsoft Graph's shape: rows under `value`, the next page at `@odata.nextLink`. */
const GRAPH = {
  url: "https://graph.microsoft.com/v1.0/users",
  rows: "value",
  nextLink: "@odata.nextLink",
};

/** The form for a new web source. `onAdd` reads it (and may ask for a secret first). */
export function WebSourceDialog({ onAdd, onClose }: { onAdd(source: Source): Promise<void>; onClose(): void }) {
  const [name, setName] = useState("web_data");
  const [url, setUrl] = useState("");
  const [format, setFormat] = useState<"json" | "csv" | "file">("json");
  const [fileFormat, setFileFormat] = useState<"parquet" | "csv" | "json">("parquet");
  const [rows, setRows] = useState("");
  const [auth, setAuth] = useState<AuthChoice>("anonymous");
  const [keyPlace, setKeyPlace] = useState<"header" | "query">("header");
  const [keyName, setKeyName] = useState("X-API-Key");
  const [clientId, setClientId] = useState("");
  const [tenant, setTenant] = useState("organizations");
  const [paging, setPaging] = useState<PagingChoice>("none");
  const [pagingPath, setPagingPath] = useState("next");
  const [pagingParam, setPagingParam] = useState("page");
  const [pageSize, setPageSize] = useState("100");
  const [sizeParam, setSizeParam] = useState("limit");
  const [maxPages, setMaxPages] = useState("100");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  function useGraph() {
    setName("graph_users");
    setUrl(GRAPH.url);
    setFormat("json");
    setRows(GRAPH.rows);
    setAuth("microsoft");
    setPaging("next_link");
    setPagingPath(GRAPH.nextLink);
  }

  function build(): Source {
    if (format === "file") return { name: name.trim() || "web_data", type: "file", path: url.trim(), format: fileFormat };
    const source: WebSource = { name: name.trim() || "web_data", type: "web", url: url.trim() };
    if (format === "csv") source.format = "csv";
    if (format === "json" && rows.trim()) source.rows = rows.trim();
    if (auth === "api_key") {
      source.auth = keyPlace === "query" ? { type: "api_key", query: keyName.trim() } : { type: "api_key", header: keyName.trim() };
    } else if (auth === "microsoft") {
      source.auth = { type: "microsoft", client_id: clientId.trim(), tenant: tenant.trim() || "organizations" };
    } else if (auth !== "anonymous") {
      source.auth = { type: auth };
    }
    if (paging === "next_link") source.paging = { type: "next_link", path: pagingPath.trim() };
    if (paging === "page") source.paging = { type: "page", param: pagingParam.trim() };
    if (paging === "offset") {
      source.paging = {
        type: "offset",
        param: pagingParam.trim(),
        size: Math.max(1, Number(pageSize) || 100),
        ...(sizeParam.trim() ? { size_param: sizeParam.trim() } : {}),
      };
    }
    if (paging !== "none" && Number(maxPages) !== 100) source.max_pages = Math.max(1, Number(maxPages) || 100);
    return source;
  }

  const problem = !(format === "file" ? /^(https?|s3):\/\//i : /^https?:\/\//i).test(url.trim())
    ? format === "file"
      ? "Enter a URL starting with https:// or s3://"
      : "Enter a URL starting with https://"
    : auth === "microsoft" && !clientId.trim()
      ? "Enter the app registration's client ID."
      : null;

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (problem) return;
    setBusy(true);
    setError(null);
    try {
      await onAdd(build());
      onClose();
    } catch (e) {
      const err = toApiError(e);
      if (err.kind !== "cancelled") setError(err.message);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title="Add web data" id="web-source-heading" onClose={onClose}>
      <form onSubmit={submit} className="flex flex-col gap-3">
        <p className="text-sm text-muted">
          Read a URL that returns JSON or CSV, or a Parquet, CSV or JSON file on the web or in a public S3 bucket. Passwords, tokens and keys are asked for separately and never saved in the report.
          {isWeb && " In the browser this works only for sites that allow requests from web pages."}
        </p>
        <div>
          <button type="button" className={button} onClick={useGraph}>
            Use Microsoft Graph
          </button>
        </div>
        <Field id="ws-name" text="Name">
          <input id="ws-name" className={control} value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" />
        </Field>
        <Field id="ws-url" text="URL">
          <input
            id="ws-url"
            className={control}
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            placeholder="https://api.example.com/v1/items"
            autoComplete="off"
            inputMode="url"
          />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field id="ws-format" text="Returns">
            <select id="ws-format" className={control} value={format} onChange={(e) => {
                const next = e.target.value as "json" | "csv" | "file";
                setFormat(next);
                if (next === "file") {
                  setAuth("anonymous");
                  setPaging("none");
                }
              }}
            >
              <option value="json">JSON</option>
              <option value="csv">CSV</option>
              <option value="file">A data file, read as needed</option>
            </select>
          </Field>
          {format === "file" && (
            <Field id="ws-file-format" text="File type" hint="Parquet is read in parts, so only what a chart needs is downloaded.">
              <select id="ws-file-format" className={control} value={fileFormat} onChange={(e) => setFileFormat(e.target.value as "parquet" | "csv" | "json")}>
                <option value="parquet">Parquet</option>
                <option value="csv">CSV</option>
                <option value="json">JSON</option>
              </select>
            </Field>
          )}
          {format === "json" && (
            <Field id="ws-rows" text="Rows are at (optional)" hint="A path such as data or result.items.">
              <input id="ws-rows" className={control} value={rows} onChange={(e) => setRows(e.target.value)} autoComplete="off" />
            </Field>
          )}
        </div>

        {format !== "file" && (
          <>
            <Field id="ws-auth" text="Sign-in">
          <select id="ws-auth" className={control} value={auth} onChange={(e) => setAuth(e.target.value as AuthChoice)}>
            <option value="anonymous">None</option>
            <option value="basic">User name and password</option>
            <option value="bearer">Bearer token</option>
            <option value="api_key">API key</option>
            <option value="microsoft" disabled={isWeb}>
              Microsoft account{isWeb ? " (desktop app)" : ""}
            </option>
          </select>
        </Field>
        {auth === "api_key" && (
          <div className="grid grid-cols-2 gap-3">
            <Field id="ws-key-place" text="Send the key as">
              <select id="ws-key-place" className={control} value={keyPlace} onChange={(e) => setKeyPlace(e.target.value as "header" | "query")}>
                <option value="header">A header</option>
                <option value="query">A URL parameter</option>
              </select>
            </Field>
            <Field id="ws-key-name" text={keyPlace === "header" ? "Header name" : "Parameter name"}>
              <input id="ws-key-name" className={control} value={keyName} onChange={(e) => setKeyName(e.target.value)} autoComplete="off" />
            </Field>
          </div>
        )}
        {auth === "microsoft" && (
          <div className="grid grid-cols-2 gap-3">
            <Field id="ws-client" text="Client ID" hint="From your app registration in Microsoft Entra.">
              <input id="ws-client" className={control} value={clientId} onChange={(e) => setClientId(e.target.value)} autoComplete="off" />
            </Field>
            <Field id="ws-tenant" text="Tenant" hint="A tenant ID or domain, or organizations.">
              <input id="ws-tenant" className={control} value={tenant} onChange={(e) => setTenant(e.target.value)} autoComplete="off" />
            </Field>
          </div>
        )}

        <Field id="ws-paging" text="More pages">
          <select id="ws-paging" className={control} value={paging} onChange={(e) => setPaging(e.target.value as PagingChoice)}>
            <option value="none">Only the first page</option>
            <option value="next_link" disabled={format === "csv"}>
              Follow a next-page link
            </option>
            <option value="page">Page numbers</option>
            <option value="offset">Row offsets</option>
          </select>
        </Field>
        {paging === "next_link" && (
          <Field id="ws-next" text="Next link is at" hint="A path such as links.next, or @odata.nextLink for Microsoft Graph.">
            <input id="ws-next" className={control} value={pagingPath} onChange={(e) => setPagingPath(e.target.value)} autoComplete="off" />
          </Field>
        )}
        {(paging === "page" || paging === "offset") && (
          <div className="grid grid-cols-3 gap-3">
            <Field id="ws-param" text={paging === "page" ? "Page parameter" : "Offset parameter"}>
              <input id="ws-param" className={control} value={pagingParam} onChange={(e) => setPagingParam(e.target.value)} autoComplete="off" />
            </Field>
            {paging === "offset" && (
              <>
                <Field id="ws-size" text="Page size">
                  <input id="ws-size" className={control} value={pageSize} onChange={(e) => setPageSize(e.target.value)} inputMode="numeric" />
                </Field>
                <Field id="ws-size-param" text="Size parameter">
                  <input id="ws-size-param" className={control} value={sizeParam} onChange={(e) => setSizeParam(e.target.value)} autoComplete="off" />
                </Field>
              </>
            )}
          </div>
        )}
          </>
        )}
        {paging !== "none" && (
          <Field id="ws-max" text="At most this many pages">
            <input id="ws-max" className={control} value={maxPages} onChange={(e) => setMaxPages(e.target.value)} inputMode="numeric" />
          </Field>
        )}

        {error && (
          <p role="alert" className="break-words text-sm text-danger">
            {error}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <button type="button" className={button} onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className={primary} disabled={busy || problem !== null} title={problem ?? undefined}>
            {busy ? "Reading..." : "Add"}
          </button>
        </div>
      </form>
    </Modal>
  );
}

const DB_KINDS: { value: DbKind; text: string; example: string }[] = [
  { value: "postgres", text: "PostgreSQL", example: "postgresql://user:password@host:5432/database" },
  { value: "mysql", text: "MySQL or MariaDB", example: "mysql://user:password@host:3306/database" },
  { value: "sqlite", text: "SQLite file", example: "C:\\data\\shop.sqlite" },
];

/**
 * Add → Database: names a connection, connects (asking for its connection string first when
 * none is saved), then adds a dataset for each chosen table.
 */
export function DatabaseDialog({
  onConnect,
  onAdd,
  onClose,
}: {
  onConnect(kind: DbKind, name: string): Promise<ConnectedDatabase>;
  onAdd(source: DatabaseSource, tables: string[]): Promise<void>;
  onClose(): void;
}) {
  const [kind, setKind] = useState<DbKind>("postgres");
  const [name, setName] = useState("warehouse");
  const [connected, setConnected] = useState<ConnectedDatabase | null>(null);
  const [chosen, setChosen] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const example = DB_KINDS.find((k) => k.value === kind)!.example;
  const nameProblem = /^[A-Za-z0-9_-]+$/.test(name.trim()) ? null : "Use only letters, digits, _ or - in the name.";

  async function attempt(action: () => Promise<void>) {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (e) {
      const err = toApiError(e);
      if (err.kind !== "cancelled") setError(err.message);
    } finally {
      setBusy(false);
    }
  }

  const [saved, setSaved] = useState<SavedConnection[]>([]);
  useEffect(() => {
    let live = true;
    api.databaseConnections().then(
      (list) => live && setSaved(list),
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);

  function open(kindToUse: DbKind, nameToUse: string) {
    void attempt(async () => {
      const result = await onConnect(kindToUse, nameToUse);
      setConnected(result);
      setChosen(result.tables.length === 1 ? [...result.tables] : []);
    });
  }

  function connect(event: React.FormEvent) {
    event.preventDefault();
    if (nameProblem) return;
    open(kind, name.trim());
  }

  function forget(connection: string) {
    if (!window.confirm(`Forget the saved connection string for ${connection}? Reports that use it will ask for it again.`)) return;
    void attempt(async () => {
      await api.forgetCredential(connection);
      setSaved((list) => list.filter((c) => c.name !== connection));
    });
  }

  const kindText = (k: DbKind) => DB_KINDS.find((d) => d.value === k)!.text;

  function add(event: React.FormEvent) {
    event.preventDefault();
    if (!connected || chosen.length === 0) return;
    void attempt(async () => {
      await onAdd(connected.source, chosen);
      onClose();
    });
  }

  const toggle = (table: string) =>
    setChosen((current) => (current.includes(table) ? current.filter((t) => t !== table) : [...current, table]));

  return (
    <Modal title="Add database" id="database-heading" onClose={onClose}>
      {!connected ? (
        <form onSubmit={connect} className="flex flex-col gap-3">
          {saved.length > 0 && (
            <section aria-labelledby="db-saved" className="flex flex-col gap-1">
              <h3 id="db-saved" className={label}>
                Saved connections
              </h3>
              <ul className="flex max-h-48 flex-col gap-1 overflow-y-auto">
                {saved.map((c) => (
                  <li key={c.name} className="flex min-h-9 items-center gap-2 rounded-md border border-border px-2">
                    <span className="flex-1 truncate text-sm">
                      {c.name} <span className="text-muted">· {kindText(c.kind)}</span>
                    </span>
                    <button type="button" className={button} disabled={busy} onClick={() => forget(c.name)}>
                      Forget
                    </button>
                    <button type="button" className={primary} disabled={busy} onClick={() => open(c.kind, c.name)}>
                      Use
                    </button>
                  </li>
                ))}
              </ul>
              <h3 className={`${label} mt-2`}>Or add a new connection</h3>
            </section>
          )}
          <p className="text-sm text-muted">
            Choose a name for this connection. Its connection string is asked for in the next step and kept in your
            system's keychain under this name, never in the report.
          </p>
          <Field id="db-kind" text="Database">
            <select id="db-kind" className={control} value={kind} onChange={(e) => setKind(e.target.value as DbKind)}>
              {DB_KINDS.map((k) => (
                <option key={k.value} value={k.value}>
                  {k.text}
                </option>
              ))}
            </select>
          </Field>
          <Field
            id="db-name"
            text="Connection name"
            hint={`A short name such as warehouse, not the connection string. That comes next and looks like ${example}`}
          >
            <input id="db-name" className={control} value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" />
          </Field>
          {error && (
            <p role="alert" className="break-words text-sm text-danger">
              {error}
            </p>
          )}
          <div className="flex justify-end gap-2">
            <button type="button" className={button} onClick={onClose}>
              Cancel
            </button>
            <button type="submit" className={primary} disabled={busy || nameProblem !== null} title={nameProblem ?? undefined}>
              {busy ? "Connecting..." : "Connect"}
            </button>
          </div>
        </form>
      ) : (
        <form onSubmit={add} className="flex flex-col gap-3">
          <fieldset className="flex flex-col gap-1">
            <legend className={label}>Tables in {connected.source.name}</legend>
            {connected.tables.length > 1 && (
              <label className="flex min-h-8 items-center gap-2 border-b border-border text-sm font-semibold">
                <input
                  type="checkbox"
                  checked={chosen.length === connected.tables.length}
                  ref={(box) => {
                    if (box) box.indeterminate = chosen.length > 0 && chosen.length < connected.tables.length;
                  }}
                  onChange={() => setChosen(chosen.length === connected.tables.length ? [] : [...connected.tables])}
                />
                Select all
              </label>
            )}
            <div className="flex max-h-64 flex-col gap-1 overflow-y-auto">
              {connected.tables.map((table) => (
                <label key={table} className="flex min-h-8 items-center gap-2 text-sm">
                  <input type="checkbox" checked={chosen.includes(table)} onChange={() => toggle(table)} />
                  {table}
                </label>
              ))}
            </div>
          </fieldset>
          {error && (
            <p role="alert" className="break-words text-sm text-danger">
              {error}
            </p>
          )}
          <div className="flex justify-end gap-2">
            <button type="button" className={button} onClick={onClose}>
              Cancel
            </button>
            <button type="submit" className={primary} disabled={busy || chosen.length === 0}>
              {busy ? "Adding..." : chosen.length > 1 ? `Add ${chosen.length} tables` : "Add"}
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
}

const SECRET_TEXT: Record<string, { title: string; hint: string }> = {
  database: {
    title: "Database connection",
    hint: "A connection string, such as host=db.example.com user=me password=... database=sales, or a SQLite file path.",
  },
  basic: { title: "User name and password", hint: "" },
  bearer: { title: "Token", hint: "Sent as Authorization: Bearer <token>." },
  api_key: { title: "API key", hint: "" },
  microsoft: { title: "Client secret", hint: "The app registration's client secret." },
};

/**
 * Asks for a connection's secret. On the desktop it is kept in the system keychain (Windows
 * Credential Manager, macOS Keychain); in the browser only while the page is open.
 */
export function CredentialDialog({ error, onDone }: { error: ApiError; onDone(saved: boolean): void }) {
  const connection = error.connection ?? "";
  const kind = error.secret ?? "database";
  const text = SECRET_TEXT[kind] ?? SECRET_TEXT.database!;
  const [user, setUser] = useState("");
  const [secret, setSecret] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const done = useRef(false);
  const finish = (saved: boolean) => {
    if (done.current) return;
    done.current = true;
    onDone(saved);
  };

  async function save(event: React.FormEvent) {
    event.preventDefault();
    const value = kind === "basic" ? `${user}:${secret}` : secret;
    if (!secret) return;
    try {
      await api.saveCredential(connection, value);
      finish(true);
    } catch (e) {
      setProblem(toApiError(e).message);
    }
  }

  return (
    <Modal title={`Sign in to ${connection}`} id="credential-heading" onClose={() => finish(false)}>
      <form onSubmit={save} className="flex flex-col gap-3">
        <p className="text-sm text-muted">
          {isWeb
            ? "Kept only while this page is open."
            : "Kept in your system's keychain for this connection, never in the report. The command line reads it from the environment variable named in the message below instead."}
        </p>
        <p className="break-words text-xs text-muted">{error.message}</p>
        {kind === "basic" && (
          <Field id="cred-user" text="User name">
            <input id="cred-user" className={control} value={user} onChange={(e) => setUser(e.target.value)} autoComplete="username" />
          </Field>
        )}
        <Field id="cred-secret" text={kind === "basic" ? "Password" : text.title} hint={text.hint || undefined}>
          <input
            id="cred-secret"
            type="password"
            className={control}
            value={secret}
            onChange={(e) => setSecret(e.target.value)}
            autoComplete="off"
          />
        </Field>
        {problem && (
          <p role="alert" className="text-sm text-danger">
            {problem}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <button type="button" className={button} onClick={() => finish(false)}>
            Cancel
          </button>
          <button type="submit" className={primary} disabled={!secret}>
            Save and continue
          </button>
        </div>
      </form>
    </Modal>
  );
}

/** Signs in with a Microsoft account: shows the code to enter at Microsoft's page and waits. */
export function SignInDialog({ error, onDone }: { error: ApiError; onDone(signedIn: boolean): void }) {
  const connection = error.connection ?? "";
  const request = error.sign_in;
  const [code, setCode] = useState<SignInCode | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const done = useRef(false);
  const finish = (ok: boolean) => {
    if (done.current) return;
    done.current = true;
    if (!ok) void api.cancelMicrosoftSignIn(connection);
    onDone(ok);
  };

  useEffect(() => {
    if (!request) return;
    let live = true;
    (async () => {
      try {
        const started = await api.startMicrosoftSignIn(connection, request.client_id, request.tenant, request.scope);
        if (!live) return;
        setCode(started);
        await api.finishMicrosoftSignIn(connection);
        if (live) finish(true);
      } catch (e) {
        const err = toApiError(e);
        if (live && err.kind !== "cancelled") setProblem(err.message);
      }
    })();
    return () => {
      live = false;
    };
    // Once per dialog.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <Modal title="Sign in with Microsoft" id="sign-in-heading" onClose={() => finish(false)}>
      <p className="text-sm text-muted">
        The source {connection} reads data as you. Your sign-in is kept in your system's keychain; the report holds no password or token.
      </p>
      {!code && !problem && <p role="status">Asking Microsoft for a code...</p>}
      {code && (
        <div className="flex flex-col gap-2">
          <p className="text-sm">
            Open <span className="select-all font-mono">{code.verification_uri}</span> in a browser and enter this code:
          </p>
          <div className="flex items-center gap-3">
            <span className="select-all rounded-md border border-border px-3 py-2 font-mono text-2xl tracking-widest">{code.user_code}</span>
            <button
              type="button"
              className={button}
              onClick={() => {
                void navigator.clipboard?.writeText(code.user_code).then(() => setCopied(true));
              }}
            >
              {copied ? "Copied" : "Copy code"}
            </button>
          </div>
          <p role="status" className="text-sm text-muted">
            Waiting for you to sign in...
          </p>
        </div>
      )}
      {problem && (
        <p role="alert" className="break-words text-sm text-danger">
          {problem}
        </p>
      )}
      <div className="flex justify-end">
        <button type="button" className={button} onClick={() => finish(false)}>
          Cancel
        </button>
      </div>
    </Modal>
  );
}
