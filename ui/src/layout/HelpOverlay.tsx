import { useEffect, useRef, useState } from "react";
import {
  assignKeys,
  comboFromEvent,
  getOverrides,
  isOverridden,
  keysFor,
  resetAllBindings,
  setBinding,
} from "../commands/bindings";
import { formatCombo, GLOBAL, listShortcuts, onShortcutsChange, scopesOf } from "../shortcuts";
import { useStudio } from "../store";
import { KEYMAP } from "../shortcuts/keymap";
import { buildKeymap, scopeLabel, withHiddenPanels } from "./keymap";
import { Icon } from "../components/Icon";
import { DialogClose } from "../components";

/** Every shortcut with its keys in effect, those of panels not on screen too. */
const allShortcuts = () => withHiddenPanels(listShortcuts(), KEYMAP, keysFor);

/** An action's default keys, whatever it has now. */
function defaultKeys(scope: string, label: string): string[] {
  const shown = listShortcuts().find((s) => s.scope === scope && s.def.label === label);
  const keys = shown?.defaults ?? KEYMAP.filter((t) => t.scope === scope).flatMap((t) => t.defs).find((d) => d.label === label)?.keys ?? [];
  return typeof keys === "string" ? [keys] : [...keys];
}

/** What a rebinding did: the key's new action, and who lost it. */
const told = (label: string, keys: string[], lost: string[]) =>
  `${keys.map(formatCombo).join(" / ")} → ${label}${lost.length ? `, no longer ${lost.map((l) => `“${l}”`).join(", ")}` : ""}`;

/**
 * The keyboard map (F1 / ?), generated from the registry: every binding by group, with the panel
 * it applies to; the focused panel's keys are highlighted and the global keys it takes over are
 * struck through. Type to filter by action or by key ("loop", "ctrl+z", "f7"). Click an action's
 * keys to rebind it: the next key press becomes its key (Esc cancels); bindings are kept in
 * this browser and can be reset one by one or all at once.
 */
export function HelpOverlay() {
  const open = useStudio((s) => s.ui.helpOpen);
  const setUi = useStudio((s) => s.setUi);
  const [, bump] = useState(0);
  const [query, setQuery] = useState("");
  useEffect(() => onShortcutsChange(() => bump((n) => n + 1)), []);
  /** The action waiting for its new key. */
  const [capture, setCapture] = useState<{ scope: string; label: string } | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  // While capturing, the next key press is the binding: taken before every other listener.
  useEffect(() => {
    if (!capture) return;
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.key === "Escape" && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
        setCapture(null);
        return;
      }
      const combo = comboFromEvent(e);
      if (!combo) return; // a lone modifier: wait for the key
      setNotice(told(capture.label, [combo], assignKeys(allShortcuts(), capture.scope, capture.label, [combo])));
      setCapture(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [capture]);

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
    setCapture(null);
    setNotice(null);
    const el = before.current.el;
    before.current.el = null;
    if (el?.isConnected) el.focus({ preventScroll: true });
  }, [open]);

  if (!open) return null;

  const close = () => setUi({ helpOpen: false });
  const scopes = before.current.scopes;
  const focused = scopes.find((s) => s !== GLOBAL);
  const groups = buildKeymap(allShortcuts(), query, scopes);
  const count = groups.reduce((n, g) => n + g.rows.length, 0);
  const customised = Object.keys(getOverrides()).length;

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
          {customised > 0 && (
            <button
              className="help-reset-all"
              title="Every action back to its default keys"
              onClick={() => {
                resetAllBindings();
                setNotice("Default keys restored");
              }}
            >
              Reset {customised} custom
            </button>
          )}
          <DialogClose onClose={close} />
        </div>
        <div className="help-cols">
          <div className="help-flow">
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
                    {(() => {
                      const capturing = capture?.scope === r.scope && capture.label === r.label;
                      const custom = isOverridden(r.scope, r.label);
                      return (
                        <>
                          <button
                            className={`help-keys${capturing ? " is-capturing" : ""}${custom ? " is-custom" : ""}`}
                            title={capturing ? "Press the new key (Esc cancels)" : "Click to rebind"}
                            onClick={() => setCapture(capturing ? null : { scope: r.scope, label: r.label })}
                          >
                            {capturing ? (
                              <kbd className="is-capturing">Press a key…</kbd>
                            ) : r.keys.length ? (
                              r.keys.map((k) => (
                                <kbd key={k.text} className={k.shadowed ? "is-shadowed" : undefined}>
                                  {k.display}
                                </kbd>
                              ))
                            ) : (
                              <kbd className="is-unbound">unbound</kbd>
                            )}
                          </button>
                          {custom && !capturing && (
                            <button className="help-row-btn" title="Back to the default keys" onClick={() => {
                              const keys = defaultKeys(r.scope, r.label);
                              setNotice(told(r.label, keys, assignKeys(allShortcuts(), r.scope, r.label, null, keys)));
                            }}>
                              ↺
                            </button>
                          )}
                          {!capturing && r.keys.length > 0 && (
                            <button className="help-row-btn" title="Remove the key" onClick={() => setBinding(r.scope, r.label, [])}>
                              <Icon name="close" size={12} />
                            </button>
                          )}
                        </>
                      );
                    })()}
                  </div>
                ))}
              </section>
            );
          })}
          </div>
          {groups.length === 0 && <div className="muted">No shortcut matches “{query}”.</div>}
        </div>
        <div className="help-foot">
          {notice && <span className="help-notice">{notice}</span>}
          <span>Click an action’s keys to rebind it</span>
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
