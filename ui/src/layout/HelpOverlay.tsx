import { useEffect, useState } from "react";
import { formatCombo, listShortcuts, onShortcutsChange } from "../shortcuts";
import { useStudio } from "../store";

/** The shortcut cheat sheet (F1 / ?), generated from the registry. */
export function HelpOverlay() {
  const open = useStudio((s) => s.ui.helpOpen);
  const setUi = useStudio((s) => s.setUi);
  const [, bump] = useState(0);
  useEffect(() => onShortcutsChange(() => bump((n) => n + 1)), []);
  if (!open) return null;

  const groups = new Map<string, { keys: string[]; label: string }[]>();
  for (const { scope, def } of listShortcuts()) {
    const g = def.group ?? scope[0].toUpperCase() + scope.slice(1);
    const keys = Array.isArray(def.keys) ? def.keys : [def.keys];
    const list = groups.get(g) ?? [];
    if (!list.some((x) => x.label === def.label)) list.push({ keys, label: def.label });
    groups.set(g, list);
  }

  return (
    <div className="overlay" onPointerDown={() => setUi({ helpOpen: false })}>
      <div className="help-sheet" onPointerDown={(e) => e.stopPropagation()}>
        <div className="help-head">
          Keyboard shortcuts
          <button className="icon-btn" onClick={() => setUi({ helpOpen: false })}>×</button>
        </div>
        <div className="help-cols">
          {[...groups].map(([g, list]) => (
            <section key={g}>
              <h4>{g}</h4>
              {list.map((s) => (
                <div className="help-row" key={s.label}>
                  <span>{s.label}</span>
                  <span>
                    {s.keys.map((k) => (
                      <kbd key={k}>{formatCombo(k)}</kbd>
                    ))}
                  </span>
                </div>
              ))}
            </section>
          ))}
        </div>
      </div>
    </div>
  );
}
