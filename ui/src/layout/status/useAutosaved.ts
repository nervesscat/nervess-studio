import { useEffect, useState } from "react";
import { api } from "../../api/client";

const POLL_MS = 10_000;

/** Unix seconds of the last autosave of the unsaved changes (null when none yet), polled while
 * there are unsaved changes. */
export function useAutosaved(dirty: boolean): number | null {
  const [at, setAt] = useState<number | null>(null);
  useEffect(() => {
    if (!dirty) {
      setAt(null);
      return;
    }
    let alive = true;
    const poll = () => {
      if (document.hidden) return;
      api.files.current().then(
        (c) => alive && setAt(c.autosaved_at ?? null),
        () => {},
      );
    };
    poll();
    const t = setInterval(poll, POLL_MS);
    return () => {
      alive = false;
      clearInterval(t);
    };
  }, [dirty]);
  return at;
}

/** "autosaved just now", "autosaved 3 min ago", "autosaved 14:02". */
export function autosavedLabel(at: number, now = Date.now() / 1000): string {
  const ago = Math.max(0, now - at);
  if (ago < 45) return "autosaved just now";
  if (ago < 3600) return `autosaved ${Math.round(ago / 60)} min ago`;
  return `autosaved ${new Date(at * 1000).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}`;
}
