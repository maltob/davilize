import { useEffect, useState } from "react";

import { registerServiceWorker } from "../web/register";

const OFFLINE_NOTICE_KEY = "davilize-offline-notice";

/** True the first time in this browser, so the "works offline" notice is shown once. */
function firstOfflineNotice(): boolean {
  try {
    if (localStorage.getItem(OFFLINE_NOTICE_KEY)) return false;
    localStorage.setItem(OFFLINE_NOTICE_KEY, "1");
  } catch {
    // No storage: show it, a repeat is harmless.
  }
  return true;
}

const banner =
  // Above the tabs along the bottom, which stay usable.
  "fixed bottom-14 left-1/2 z-50 flex -translate-x-1/2 items-center gap-3 rounded-md border border-border bg-surface px-4 py-2 text-sm text-text shadow-lg";
const button =
  "rounded-md bg-accent px-3 py-1 text-sm font-semibold text-accent-text hover:opacity-90 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent";

/**
 * Web version only. Tells the person once that the first visit stored the app and it now works
 * offline, and offers a reload when the service worker has a newer version waiting.
 */
export function UpdateBanner() {
  const [apply, setApply] = useState<(() => void) | null>(null);
  const [offline, setOffline] = useState(false);

  useEffect(() => {
    registerServiceWorker(
      (fn) => setApply(() => fn),
      () => {
        if (firstOfflineNotice()) setOffline(true);
      },
    );
  }, []);

  useEffect(() => {
    if (!offline) return;
    const timer = window.setTimeout(() => setOffline(false), 12000);
    return () => window.clearTimeout(timer);
  }, [offline]);

  if (apply) {
    return (
      <div role="status" className={banner}>
        <span>A new version of Davilize is ready.</span>
        <button type="button" onClick={apply} className={button}>
          Reload
        </button>
      </div>
    );
  }
  if (offline) {
    return (
      <div role="status" className={banner}>
        <span>Davilize is saved in this browser and works offline now.</span>
        <button type="button" onClick={() => setOffline(false)} className={button}>
          Got it
        </button>
      </div>
    );
  }
  return null;
}
