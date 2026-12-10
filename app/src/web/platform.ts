// The app runs in two places: the desktop shell (Tauri) and a plain web page. The web
// page has no file system or native engine, so it uses `src/web/` instead of Tauri commands.

export const isWeb: boolean = typeof window !== "undefined" && !("__TAURI_INTERNALS__" in window);

/** Where to get the desktop app and the command line, for what a browser cannot do. */
export const DESKTOP_URL = "https://github.com/maltob/davilize#readme";

/** Export formats the web page can write. The rest need the desktop app or the CLI. */
export const WEB_EXPORT_FORMATS = ["interactive", "interactive-offline", "html", "xlsx", "csv", "png", "pdf", "twb", "twbx", "pbit", "pbip", "pbix"];

/** The URL of a file served next to the page (the web build uses relative asset paths). */
export function assetUrl(path: string): string {
  const given = viewerAssets()?.files[path];
  if (given) return given;
  return new URL(`${import.meta.env.BASE_URL}${path}`, document.baseURI).href;
}

/**
 * Where an interactive report (a single HTML file, see `src/viewer/`) found the engine: its page
 * sets this before loading the viewer. Keys of `files` are paths as `assetUrl` takes them.
 * `extensions` is the DuckDB extension repository, or null when the page carries no extensions.
 */
export interface ViewerAssets {
  files: Record<string, string>;
  extensions: string | null;
}

export function viewerAssets(): ViewerAssets | undefined {
  return (globalThis as { DAVILIZE_ASSETS?: ViewerAssets }).DAVILIZE_ASSETS;
}
