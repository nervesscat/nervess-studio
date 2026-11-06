import { useEffect, useRef, useState } from "react";
import { formatCombo, GLOBAL, listShortcuts } from "../../shortcuts";

/** Groups of global shortcuts the View menu lists, in order. */
const SECTIONS = ["View", "Layout"];

/** The View menu: panels and layouts, generated from the global shortcuts so keys never drift. */
export function ViewMenu() {
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState({ left: 0, top: 0 });
  const btn = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!open) return;
    const r = btn.current?.getBoundingClientRect();
    if (r) setPos({ left: r.left, top: r.bottom + 2 });
    const close = (e: PointerEvent) => {
      if (!(e.target as HTMLElement).closest('[data-menu="view"]')) setOpen(false);
    };
    window.addEventListener("pointerdown", close);
    return () => window.removeEventListener("pointerdown", close);
  }, [open]);

  const globals = open ? listShortcuts().filter((s) => s.scope === GLOBAL) : [];

  return (
    <>
      <button ref={btn} className={`fm-btn${open ? " on" : ""}`} data-menu="view" onClick={() => setOpen(!open)} title="View">
        View
      </button>
      {open && (
        <div className="fm-menu" style={pos} data-menu="view">
          {SECTIONS.map((section, i) => (
            <div key={section} className="fm-section">
              {i > 0 && <div className="fm-sep">{section}</div>}
              {globals
                .filter(({ def }) => def.group === section)
                .map(({ def }) => {
                  const keys = Array.isArray(def.keys) ? def.keys : [def.keys];
                  return (
                    <button
                      key={def.label}
                      className="fm-item"
                      onClick={() => {
                        setOpen(false);
                        // After the menu is gone, so focus-moving actions keep their focus.
                        requestAnimationFrame(() => def.run(new KeyboardEvent("keydown")));
                      }}
                    >
                      <span>{def.label}</span>
                      <kbd>{formatCombo(keys[0])}</kbd>
                    </button>
                  );
                })}
            </div>
          ))}
        </div>
      )}
    </>
  );
}
