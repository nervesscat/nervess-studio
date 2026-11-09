import { useEffect, useState } from "react";

const REPO = "https://github.com/nervesscat/nervess-studio";

const listeners = new Set<() => void>();

/** Help → About nervess studio. */
export function openAbout(): void {
  for (const f of listeners) f();
}

/** The About sheet: what the studio is and where it lives. Mounted by the menu bar. */
export function About() {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const show = () => setOpen(true);
    listeners.add(show);
    return () => void listeners.delete(show);
  }, []);
  if (!open) return null;
  const close = () => setOpen(false);
  return (
    <div className="overlay" onPointerDown={close}>
      <div
        className="fd"
        role="dialog"
        aria-label="About nervess studio"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
        }}
      >
        <div className="help-head">
          About nervess studio
          <button className="icon-btn" onClick={close}>
            ×
          </button>
        </div>
        <div className="fd-body">
          <div>A DAW for humans and AI agents alike: retro synths and effects, plugin hosting, and an MCP server through which agents compose, edit and mix.</div>
          <div className="muted">
            Source, issues and the manual:{" "}
            <a href={REPO} target="_blank" rel="noopener noreferrer">
              {REPO.replace("https://", "")}
            </a>
          </div>
        </div>
        <div className="fd-foot">
          <button autoFocus className="on" onClick={close}>
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
