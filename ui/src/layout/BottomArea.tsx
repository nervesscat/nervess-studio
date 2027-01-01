import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useStudio, type BottomTab } from "../store";
import { keyHint, tip, useShortcutTips } from "../shortcuts/tip";
import { captureScrolls, restoreScrolls, type ScrollMemo } from "./tabMemory";

/** Each tab is shown by a global shortcut (`shortcut`, else its own label); its key is read from there. */
export const TABS: { id: BottomTab; label: string; shortcut?: string }[] = [
  { id: "pianoroll", label: "Piano roll" },
  { id: "mixer", label: "Mixer" },
  { id: "meters", label: "Meters" },
  { id: "rack", label: "Device rack" },
  { id: "presets", label: "Presets" },
  { id: "taste", label: "Taste profile" },
  { id: "input", label: "Input", shortcut: "Input (MIDI, audio, mappings)" },
  { id: "controllers", label: "Controllers", shortcut: "Controllers (scripts, test, what the knobs control)" },
  { id: "midimon", label: "MIDI monitor" },
  { id: "routing", label: "Routing" },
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
  const bar = useRef<HTMLDivElement>(null);
  const [cut, setCut] = useState(false);
  useLayoutEffect(() => {
    const el = bar.current;
    if (!el) return;
    const measure = () => setCut(el.scrollLeft + el.clientWidth < el.scrollWidth - 1);
    // The wheel runs along the tabs that do not fit.
    const onWheel = (e: WheelEvent) => {
      if (el.scrollWidth <= el.clientWidth || e.deltaY === 0) return;
      e.preventDefault();
      el.scrollLeft += e.deltaY;
    };
    const size = new ResizeObserver(measure);
    size.observe(el);
    el.addEventListener("scroll", measure);
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      size.disconnect();
      el.removeEventListener("scroll", measure);
      el.removeEventListener("wheel", onWheel);
    };
  }, []);
  // A tab opened with its key or from a menu comes into view.
  useLayoutEffect(() => {
    const el = bar.current;
    const shown = open && el?.querySelector(".tab.active")?.getBoundingClientRect();
    if (!el || !shown) return;
    const box = el.getBoundingClientRect();
    if (shown.left < box.left || shown.right > box.right - 30) el.scrollLeft += shown.left + shown.width / 2 - (box.left + box.width / 2);
  }, [tab, open]);
  return (
    <section className={`bottom-area${open ? "" : " collapsed"}`}>
      <div ref={bar} className={`tabbar${cut ? " is-cut" : ""}`} role="tablist">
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
