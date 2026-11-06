import type { ReactNode } from "react";
import { useStudio, type BottomTab } from "../store";
import { formatCombo } from "../shortcuts";

export const TABS: { id: BottomTab; label: string; keys: string }[] = [
  { id: "pianoroll", label: "Piano roll", keys: "F7" },
  { id: "mixer", label: "Mixer", keys: "F9" },
  { id: "rack", label: "Device rack", keys: "F6" },
  { id: "presets", label: "Presets", keys: "Alt+4" },
  { id: "input", label: "Input", keys: "Alt+6" },
  { id: "controllers", label: "Controllers", keys: "Alt+7" },
  { id: "midimon", label: "MIDI monitor", keys: "Alt+8" },
  { id: "routing", label: "Routing", keys: "Alt+9" },
];

/**
 * The editor area under the playlist: one tab shown at a time. Every editor stays mounted so it
 * keeps its scroll, zoom and selection when you switch away and back.
 */
export function BottomArea({ panels }: { panels: Record<BottomTab, ReactNode> }) {
  const tab = useStudio((s) => s.ui.bottomTab);
  const open = useStudio((s) => s.ui.bottomOpen);
  const setUi = useStudio((s) => s.setUi);
  return (
    <section className={`bottom-area${open ? "" : " collapsed"}`}>
      <div className="tabbar" role="tablist">
        {TABS.map((t) => (
          <button
            key={t.id}
            role="tab"
            aria-selected={open && tab === t.id}
            className={`tab${open && tab === t.id ? " active" : ""}`}
            title={`${t.label} (${formatCombo(t.keys)})`}
            onClick={() => setUi(open && tab === t.id ? { bottomOpen: false } : { bottomOpen: true, bottomTab: t.id })}
          >
            {t.label}
            <kbd>{t.keys}</kbd>
          </button>
        ))}
        <span className="tabbar-fill" />
        <button
          className="icon-btn"
          title={open ? "Hide editor area" : "Show editor area"}
          onClick={() => setUi({ bottomOpen: !open })}
        >
          {open ? "▾" : "▴"}
        </button>
      </div>
      {TABS.map((t) => (
        <div key={t.id} className="tab-body" data-scope={t.id} tabIndex={-1} hidden={!open || tab !== t.id}>
          {panels[t.id]}
        </div>
      ))}
    </section>
  );
}
