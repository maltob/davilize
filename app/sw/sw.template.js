// Service worker for the web version. The build (vite.config.ts) fills in VERSION, PRECACHE and
// THREADS.
//
// It stores the whole app, including the DuckDB-Wasm engine and the Rust module, the first time
// the page loads, and then answers from that store: the page opens and works with no network.
// A new build installs beside the old one and waits; the page offers a "Reload" button, so an
// update never swaps files under a report that is open.
//
// It also adds the two headers that make a page cross-origin isolated, which the browser requires
// before it allows threads, so that they work on hosts that cannot send headers (GitHub Pages).

const VERSION = "__VERSION__";
const PRECACHE = __PRECACHE__;
// The engine with threads (9 MB, packed): stored after a page has used it, in this order.
const THREADS = __THREADS__;
const CACHE = `davilize-${VERSION}`;
const scope = self.registration.scope;

self.addEventListener("install", (event) => {
  event.waitUntil(
    (async () => {
      const cache = await caches.open(CACHE);
      // One at a time: the DuckDB engine alone is 9 MB, packed.
      for (const file of PRECACHE) {
        await cache.add(new Request(new URL(file, scope), { cache: "reload" }));
      }
    })(),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      for (const key of await caches.keys()) {
        if (key.startsWith("davilize-") && key !== CACHE) await caches.delete(key);
      }
      await self.clients.claim();
    })(),
  );
});

self.addEventListener("message", (event) => {
  if (event.data && event.data.type === "SKIP_WAITING") self.skipWaiting();
  if (event.data && event.data.type === "KEEP_THREADS") event.waitUntil(keepThreads());
});

let keeping;
function keepThreads() {
  keeping ??= (async () => {
    const cache = await caches.open(CACHE);
    for (const file of THREADS) {
      const url = new URL(file, scope);
      if (!(await cache.match(url))) await cache.add(url);
    }
  })().catch(() => {
    // Offline or no room: the next visit tries again.
    keeping = undefined;
  });
  return keeping;
}

/** The response with the headers that allow threads. */
function isolated(response) {
  // A redirect or an opaque response cannot be copied, and needs no headers.
  if (response.type === "opaqueredirect" || response.type === "opaque" || response.redirected) return response;
  const headers = new Headers(response.headers);
  headers.set("Cross-Origin-Opener-Policy", "same-origin");
  headers.set("Cross-Origin-Embedder-Policy", "require-corp");
  const empty = [101, 204, 205, 304].includes(response.status);
  return new Response(empty ? null : response.body, { status: response.status, statusText: response.statusText, headers });
}

self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.method !== "GET") return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;

  event.respondWith(
    (async () => {
      const cache = await caches.open(CACHE);
      const hit =
        (await cache.match(request, { ignoreSearch: true })) ||
        // Any page of the app is the app: serve the cached start page.
        (request.mode === "navigate" ? await cache.match(new URL("index.html", scope)) : undefined);
      if (hit) return isolated(hit);
      const response = await fetch(request);
      // Large DuckDB extensions are not stored on the first visit (see PRECACHE); keep one the
      // first time a report loads it, so it works offline from then on.
      if (response.ok && url.pathname.includes("/duckdb-extensions/")) {
        await cache.put(request, response.clone());
      }
      return isolated(response);
    })(),
  );
});
