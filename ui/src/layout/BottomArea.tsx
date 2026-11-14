import { useLayoutEffect, useRef, type ReactNode } from "react";
import { useStudio, type BottomTab } from "../store";
import { keyHint, tip, useShortcutTips } from "../shortcuts/tip";
import { captureScrolls, restoreScrolls, type ScrollMemo } from "./tabMemory";

/** Each tab is shown by a global shortcut (`shortcut`, else its own label); its key is read from there. */
export const TABS: { id: BottomTab; label: string; shortcut?: string }[] = [
  { id: "pianoroll", label: "Piano roll" },
  { id: "mixer", label: "Mixer" },
  { id: "rack", label: "Device rack" },
  { id: "presets", label: "Presets" },
  { id: "taste", label: "Profile", shortcut: "Taste profile" },
  { id: "input", label: "Input", shortcut: "Input (MIDI, audio, mappings)" },
  { id: "controllers", label: "Controllers", shortcut: "Controllers (scripts, test, what the knobs control)" },
  { id: "midimon", label: "MIDI monitor" },
  { id: "routing", label: "Routing", shortcut: "Routing matrix" },
];

/**
 * The editor area under the playlist: one tab shown at a time. Only the shown editor is rendered:
 * a hidden one would re-render on every project change, for nobody to see.
 */
export function BottomArea({ panels }: { panels: Record<BottomTab, ReactNode> }) {
  useShortcutTips();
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
            title={tip(t.label, t.shortcut ?? t.label)}
            onClick={() => setUi(open && tab === t.id ? { bottomOpen: false } : { bottomOpen: true, bottomTab: t.id })}
          >
            {t.label}
            {keyHint(t.shortcut ?? t.label) && <kbd>{keyHint(t.shortcut ?? t.label)}</kbd>}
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
          {open && tab === t.id ? <ShownTab id={t.id}>{panels[t.id]}</ShownTab> : null}
        </div>
      ))}
    </section>
  );
}

const scrollMemory = new Map<BottomTab, ScrollMemo>();

/**
 * The shown tab's content. Unmounting it keeps the scroll positions of its scrollable elements, and
 * mounting it again restores them. The wrapper is `display: contents`, so the layout is unchanged.
 */
function ShownTab({ id, children }: { id: BottomTab; children: ReactNode }) {
  const host = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    restoreScrolls(host.current, scrollMemory.get(id) ?? []);
    return () => {
      // A layout effect's cleanup runs before the unmounted DOM is removed, so the positions are still readable.
      scrollMemory.set(id, captureScrolls(host.current));
    };
  }, [id]);
  return (
    <div ref={host} style={{ display: "contents" }}>
      {children}
    </div>
  );
}
