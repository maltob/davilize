// Dialogs for connected data: adding a web source, entering a connection's secret, and
// signing in with a Microsoft account.
import { useEffect, useRef, useState, type ReactNode } from "react";

import { api, toApiError } from "../api";
import type { ApiError, Paging, SignInCode, WebAuth, WebSource } from "../types";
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
export function WebSourceDialog({ onAdd, onClose }: { onAdd(source: WebSource): Promise<void>; onClose(): void }) {
  const [name, setName] = useState("web_data");
  const [url, setUrl] = useState("");
  const [format, setFormat] = useState<"json" | "csv">("json");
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

  function build(): WebSource {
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

  const problem = !/^https?:\/\//i.test(url.trim())
    ? "Enter a URL starting with https://"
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
          Read a URL that returns JSON or CSV. Passwords, tokens and keys are asked for separately and never saved in the report.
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
            <select id="ws-format" className={control} value={format} onChange={(e) => setFormat(e.target.value as "json" | "csv")}>
              <option value="json">JSON</option>
              <option value="csv">CSV</option>
            </select>
          </Field>
          {format === "json" && (
            <Field id="ws-rows" text="Rows are at (optional)" hint="A path such as data or result.items.">
              <input id="ws-rows" className={control} value={rows} onChange={(e) => setRows(e.target.value)} autoComplete="off" />
            </Field>
          )}
        </div>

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
