import { useEffect, useRef, useState } from "react";
import { GLOBAL, listShortcuts, onShortcutsChange, scopesOf } from "../shortcuts";
import { useStudio } from "../store";
import { buildKeymap, scopeLabel } from "./keymap";

/**
 * The keyboard map (F1 / ?), generated from the registry: every binding by group, with the panel
 * it applies to; the focused panel's keys are highlighted and the global keys it takes over are
 * struck through. Type to filter by action or by key ("loop", "ctrl+z", "f7").
 */
export function HelpOverlay() {
  const open = useStudio((s) => s.ui.helpOpen);
  const setUi = useStudio((s) => s.setUi);
  const [, bump] = useState(0);
  const [query, setQuery] = useState("");
  useEffect(() => onShortcutsChange(() => bump((n) => n + 1)), []);

  // Where focus was when the map opened (before its search field takes it), to show what applies
  // there and to give focus back on close.
  const wasOpen = useRef(false);
  const before = useRef<{ el: HTMLElement | null; scopes: string[] }>({ el: null, scopes: [] });
  if (open && !wasOpen.current) {
    const el = document.activeElement as HTMLElement | null;
    before.current = { el, scopes: scopesOf(el) };
  }
  wasOpen.current = open;

  useEffect(() => {
    if (open) return;
    setQuery("");
    const el = before.current.el;
    before.current.el = null;
    if (el?.isConnected) el.focus({ preventScroll: true });
  }, [open]);

  if (!open) return null;

  const close = () => setUi({ helpOpen: false });
  const scopes = before.current.scopes;
  const focused = scopes.find((s) => s !== GLOBAL);
  const groups = buildKeymap(listShortcuts(), query, scopes);
  const count = groups.reduce((n, g) => n + g.rows.length, 0);

  return (
    <div className="overlay" onPointerDown={close}>
      <div className="help-sheet" role="dialog" aria-label="Keyboard map" onPointerDown={(e) => e.stopPropagation()}>
        <div className="help-head">
          <span className="help-title">Keyboard map</span>
          <input
            className="help-search"
            autoFocus
            placeholder="Filter by action or key: loop, ctrl+z, f7…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                if (query) setQuery("");
                else close();
              } else if (e.key === "F1") close();
              else return;
              e.preventDefault();
              e.stopPropagation();
            }}
          />
          <span className="help-focus" title="Panel keys apply while that panel has focus; click it or use its F-key">
            Focus:{" "}
            <span className={`help-chip${focused ? " is-active" : ""}`}>{focused ? scopeLabel(focused) : "none (global keys only)"}</span>
          </span>
          <span className="help-count">{count}</span>
          <button className="icon-btn" title="Close (Esc)" onClick={close}>
            ×
          </button>
        </div>
        <div className="help-cols">
          {groups.map((g) => {
            const mixed = g.scopes.length > 1;
            return (
              <section key={g.name} className={`help-group${g.active ? " is-active" : ""}`}>
                <h4>
                  {g.name}
                  {!mixed && g.scopes[0] !== GLOBAL && (
                    <span className={`help-chip${g.active ? " is-active" : ""}`}>{scopeLabel(g.scopes[0])} focused</span>
                  )}
                </h4>
                {g.rows.map((r) => (
                  <div
                    className={`help-row${r.active ? " is-active" : ""}${r.shadowed ? " is-shadowed" : ""}`}
                    key={`${r.scope}:${r.label}`}
                    title={r.shadowed && focused ? `${scopeLabel(focused)} uses this key while focused` : undefined}
                  >
                    <span className="help-label">{r.label}</span>
                    {mixed && r.scope !== GLOBAL && <span className={`help-chip${r.active ? " is-active" : ""}`}>{scopeLabel(r.scope)}</span>}
                    <span className="help-keys">
                      {r.keys.map((k) => (
                        <kbd key={k.text} className={k.shadowed ? "is-shadowed" : undefined}>
                          {k.display}
                        </kbd>
                      ))}
                    </span>
                  </div>
                ))}
              </section>
            );
          })}
          {groups.length === 0 && <div className="muted">No shortcut matches “{query}”.</div>}
        </div>
        <div className="help-foot">
          <span>
            <span className="help-chip is-active">Highlighted</span> applies where focus is now
          </span>
          <span>
            <kbd className="is-shadowed">Struck</kbd> taken by the focused panel
          </span>
          <span>Panel keys work while the panel has focus: click it, or F5 playlist · F7 piano roll · F9 mixer · F6 rack</span>
        </div>
      </div>
    </div>
  );
}
