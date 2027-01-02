// Getting around a chain that is longer than the rack: every device by name over the cards, those in
// sight marked, and the wheel running along the chain.

import { useEffect, useState, type RefObject } from "react";
import type { Device, Id } from "../../api/types";
import { useStudio } from "../../store";
import { reveal } from "./DeviceCard";

/** Whether the wheel has something to scroll up or down between `from` and the chain `to`. */
function scrollsInside(from: Element | null, to: Element, dy: number): boolean {
  for (let n = from; n && n !== to; n = n.parentElement) {
    if (n.scrollHeight <= n.clientHeight + 1 || !/auto|scroll/.test(getComputedStyle(n).overflowY)) continue;
    if (dy < 0 ? n.scrollTop > 0 : n.scrollTop + n.clientHeight < n.scrollHeight - 1) return true;
  }
  return false;
}

interface Props {
  devices: readonly Device[];
  /** The row of cards. */
  chain: RefObject<HTMLDivElement | null>;
}

export function ChainMap({ devices, chain }: Props) {
  const select = useStudio((s) => s.select);
  const selected = useStudio((s) => s.selectedDevice);
  // The cards in sight (at least half of one, or filling half the rack); null while all of them fit.
  const [seen, setSeen] = useState<readonly Id[] | null>(null);
  const ids = devices.map((d) => d.id).join();

  // After the layout: the cards come later in the tree, so their row is not there before that.
  useEffect(() => {
    const el = chain.current;
    if (!el) return;
    const cards = () => [...el.querySelectorAll<HTMLElement>("[data-device]")];
    const measure = () => {
      const box = el.getBoundingClientRect();
      const all = cards();
      // The slot for one more effect may be past the edge: that hides no device.
      const end = all.length ? all[all.length - 1].getBoundingClientRect().right - box.left + el.scrollLeft : 0;
      if (all.length < 2 || end <= el.clientWidth + 1) return setSeen(null);
      const now = all
        .filter((c) => {
          const r = c.getBoundingClientRect();
          return Math.min(r.right, box.right) - Math.max(r.left, box.left) >= Math.min(r.width, box.width) / 2;
        })
        .map((c) => Number(c.dataset.device));
      setSeen((was) => (was && was.join() === now.join() ? was : now));
    };
    const onWheel = (e: WheelEvent) => {
      if (e.defaultPrevented || e.ctrlKey || e.deltaY === 0 || el.scrollWidth <= el.clientWidth) return;
      if (scrollsInside(e.target as Element, el, e.deltaY)) return;
      e.preventDefault();
      el.scrollLeft += e.deltaY;
    };
    const size = new ResizeObserver(measure);
    size.observe(el);
    cards().forEach((c) => size.observe(c));
    el.addEventListener("scroll", measure);
    el.addEventListener("wheel", onWheel, { passive: false });
    measure();
    return () => {
      size.disconnect();
      el.removeEventListener("scroll", measure);
      el.removeEventListener("wheel", onWheel);
    };
  }, [chain, ids]);

  if (!seen) return null;
  return (
    <nav className="rack-map" aria-label="Devices in the chain">
      {devices.map((d) => (
        <button
          key={d.id}
          className={`rack-map-item${seen.includes(d.id) ? " is-seen" : ""}${d.id === selected ? " is-selected" : ""}${d.bypass ? " is-bypassed" : ""}`}
          aria-current={d.id === selected || undefined}
          title={d.bypass ? `${d.name} (bypassed)` : undefined}
          onClick={() => {
            select({ selectedDevice: d.id });
            const card = chain.current?.querySelector<HTMLElement>(`[data-device="${d.id}"]`);
            if (card) reveal(card);
          }}
        >
          {d.name}
        </button>
      ))}
    </nav>
  );
}
