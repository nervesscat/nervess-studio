// Errors the page raised, sent to the studio's dev error log (POST /api/dev/errors) so an agent
// or a developer can read them back. Nothing here shows in the UI. A report that fails to send
// is dropped: reporting must never raise an error of its own.

export interface DevErrorReport {
  message: string;
  level?: "warn" | "error";
  stack?: string;
  context?: Record<string, unknown>;
}

/** Reports sent per page load at most; a loop in the page must not flood the log. */
export const MAX_REPORTS = 100;
/** The same message within this many ms is sent once. */
export const DEDUPE_MS = 10_000;

let sent = 0;
const lastSent = new Map<string, number>();

/** Where the page is, for the report; empty outside a browser. */
function pagePath(): string | undefined {
  return typeof location === "undefined" ? undefined : location.pathname;
}

/** Sends one report, unless it was sent just before or the page has sent its quota. */
export function reportDevError(report: DevErrorReport, now = Date.now()): boolean {
  try {
    const key = report.message.slice(0, 200);
    const last = lastSent.get(key);
    if (sent >= MAX_REPORTS || (last !== undefined && now - last < DEDUPE_MS)) return false;
    lastSent.set(key, now);
    sent += 1;
    void fetch("/api/dev/errors", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ ...report, context: { ...report.context, url: pagePath() } }),
      keepalive: true,
    }).catch(() => undefined);
    return true;
  } catch {
    return false;
  }
}

/** Reports the page's uncaught errors and unhandled promise rejections. Call once at start. */
export function installDevErrorCapture(): void {
  window.addEventListener("error", (event) => {
    reportDevError({
      message: event.message || "uncaught error",
      stack: event.error instanceof Error ? event.error.stack : undefined,
      context: { source: event.filename, line: event.lineno },
    });
  });
  window.addEventListener("unhandledrejection", (event) => {
    const reason: unknown = event.reason;
    reportDevError({
      message: reason instanceof Error ? reason.message : `unhandled rejection: ${String(reason)}`,
      stack: reason instanceof Error ? reason.stack : undefined,
    });
  });
}

/** Test hook: forget what was sent. */
export function resetDevErrorsForTest(): void {
  sent = 0;
  lastSent.clear();
}
