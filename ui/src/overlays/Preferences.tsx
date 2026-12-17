import { useState } from "react";
import { layoutPatch } from "../layout/presets";
import { THEMES } from "../layout/theme";
import { formatCombo, GLOBAL, listShortcuts, useShortcuts } from "../shortcuts";
import { bindKeys, PREFERENCES_KEYS } from "../shortcuts/keymap";
import { useStudio } from "../store";
import "./overlays.css";

/** Runs a registered shortcut by label, if one is there (a sheet owned by another panel). */
function runShortcut(label: string): boolean {
  const s = listShortcuts().find((x) => x.def.label === label);
  if (!s) return false;
  s.def.run(new KeyboardEvent("keydown"));
  return true;
}

/**
 * File → Preferences (Ctrl+,): the studio's settings in one sheet: the colour theme, the
 * layout, and the way to the key bindings, autosave and agent connection, each of which keeps
 * its own sheet.
 */
export function Preferences() {
  const [open, setOpen] = useState(false);
  const theme = useStudio((s) => s.ui.theme);
  const setUi = useStudio((s) => s.setUi);
  const setLayout = useStudio((s) => s.setLayout);
  const setDialog = useStudio((s) => s.setDialog);
  useShortcuts(GLOBAL, bindKeys(PREFERENCES_KEYS, { "Preferences…": () => setOpen((o) => !o) }));
  if (!open) return null;
  const close = () => setOpen(false);
  const then = (f: () => void) => () => {
    close();
    f();
  };
  const hasConnect = listShortcuts().some((s) => s.def.label === "Connect an agent…");

  return (
    <div
      className="overlay ask-overlay"
      onPointerDown={close}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.stopPropagation();
        close();
      }}
    >
      <div className="ask-sheet pf-sheet" role="dialog" aria-label="Preferences" onPointerDown={(e) => e.stopPropagation()}>
        <div className="ask-head">
          <span className="ask-title">Preferences</span>
          <span className="muted">Kept in this browser</span>
          <span className="tabbar-fill" />
          <button className="icon-btn" title="Close (Esc)" aria-label="Close" onClick={close}>
            ×
          </button>
        </div>
        <div className="pf-body">
          <section className="pf-section">
            <div className="pf-label">Colour theme</div>
            <div className="pf-themes" role="radiogroup" aria-label="Colour theme">
              {THEMES.map((t) => (
                <button
                  key={t.id}
                  type="button"
                  role="radio"
                  aria-checked={theme === t.id}
                  autoFocus={theme === t.id}
                  className={`pf-theme${theme === t.id ? " is-on" : ""}`}
                  onClick={() => setUi({ theme: t.id })}
                >
                  <span className="pf-theme-name">{t.name}</span>
                  <span className="pf-theme-desc">{t.description}</span>
                </button>
              ))}
            </div>
            <div className="pf-hint muted">{formatCombo("Ctrl+Alt+T")} steps through them from anywhere.</div>
          </section>
          <section className="pf-section">
            <div className="pf-label">Layout</div>
            <div className="pf-row">
              <button onClick={() => setLayout(layoutPatch("reset", useStudio.getState().ui, window.innerHeight))}>Reset panes to their default sizes</button>
              <button onClick={() => setLayout({ browserOpen: true, logOpen: true, bottomOpen: true })}>Show every pane</button>
            </div>
          </section>
          <section className="pf-section">
            <div className="pf-label">More settings</div>
            <div className="pf-row">
              <button onClick={then(() => setUi({ helpOpen: true }))}>Keyboard map and key bindings… ({formatCombo("F1")})</button>
              <button onClick={then(() => setDialog("unsaved"))}>Autosave and unsaved work…</button>
              {hasConnect && <button onClick={then(() => void runShortcut("Connect an agent…"))}>Connect an agent…</button>}
            </div>
          </section>
        </div>
      </div>
    </div>
  );
}
