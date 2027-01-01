import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { useStudio } from "../store";
import { dismissToast, errorText, getToasts, onToastsChange, tickToasts, toast } from "./toasts";
import "./overlays.css";

/**
 * Toasts, bottom centre: every error a command, save or transport call returned (the store's
 * `error`), stacked newest last, the same message counted rather than repeated. Errors stay
 * longer than notices; hovering one holds it; a click dismisses it.
 */
export function Toasts() {
  const list = useSyncExternalStore(onToastsChange, getToasts);
  const [hovered, setHovered] = useState<number | null>(null);
  const hoveredRef = useRef(hovered);
  hoveredRef.current = hovered;

  // The store keeps one error at a time; each one raised becomes a toast.
  useEffect(
    () =>
      useStudio.subscribe((s, prev) => {
        if (s.error && s.error !== prev.error) {
          toast(errorText(s.error), "error");
          useStudio.getState().setError(null);
        }
      }),
    [],
  );

  useEffect(() => {
    if (list.length === 0) return;
    const t = setInterval(() => tickToasts(hoveredRef.current), 250);
    return () => clearInterval(t);
  }, [list.length]);

  if (list.length === 0) return null;
  return (
    <div className="toasts" role="status" aria-live="polite">
      {list.map((t) => (
        <div
          key={t.id}
          className={`toast toast-${t.kind}`}
          role={t.kind === "error" ? "alert" : undefined}
          title="Click to dismiss"
          onPointerEnter={() => setHovered(t.id)}
          onPointerLeave={() => setHovered(null)}
          onClick={() => dismissToast(t.id)}
        >
          <span className="toast-text">{t.text}</span>
          {t.count > 1 && <span className="toast-count">×{t.count}</span>}
          {t.action && (
            <button className="toast-action" title={t.action.label} onClick={t.action.run}>
              {t.action.label}
            </button>
          )}
        </div>
      ))}
    </div>
  );
}
