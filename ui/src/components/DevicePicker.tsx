import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { DeviceInfo } from "../api/types";
import "./widgets.css";

/** Devices of `role` matching `query` (name, kind, category, description), by category. */
export function filterDevices(devices: readonly DeviceInfo[], role: DeviceInfo["role"], query: string): [string, DeviceInfo[]][] {
  const q = query.trim().toLowerCase();
  const map = new Map<string, DeviceInfo[]>();
  for (const d of devices) {
    if (d.role !== role) continue;
    if (q && ![d.name, d.kind, d.category, d.description].some((s) => s?.toLowerCase().includes(q))) continue;
    const c = d.category || "Other";
    map.set(c, [...(map.get(c) ?? []), d]);
  }
  return [...map.entries()]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([c, ds]) => [c, [...ds].sort((a, b) => a.name.localeCompare(b.name))]);
}

export interface DevicePickerProps {
  devices: readonly DeviceInfo[];
  role: DeviceInfo["role"];
  /** Button text. */
  label: string;
  title?: string;
  /** Highlighted as the current choice. */
  current?: string;
  className?: string;
  onPick: (kind: string) => void;
}

/** A button that opens a searchable, keyboard-driven list of instruments or effects. */
export function DevicePicker({ devices, role, label, title, current, className, onPick }: DevicePickerProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [pos, setPos] = useState<{ left: number; top: number; maxH: number }>({ left: 0, top: 0, maxH: 300 });
  const button = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);

  const groups = useMemo(() => filterDevices(devices, role, query), [devices, role, query]);
  const flat = groups.flatMap(([, ds]) => ds);

  useLayoutEffect(() => {
    if (!open || !button.current) return;
    const r = button.current.getBoundingClientRect();
    const below = window.innerHeight - r.bottom - 8;
    const above = r.top - 8;
    const maxH = Math.min(360, Math.max(below, above));
    const top = below >= 200 || below >= above ? r.bottom + 2 : Math.max(8, r.top - 2 - maxH);
    setPos({ left: Math.min(r.left, window.innerWidth - 260), top, maxH });
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const close = (e: PointerEvent) => {
      if (!pop.current?.contains(e.target as Node) && !button.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", close, true);
    return () => document.removeEventListener("pointerdown", close, true);
  }, [open]);

  useEffect(() => setActive(0), [query]);

  const pick = (d: DeviceInfo | undefined) => {
    if (!d) return;
    setOpen(false);
    setQuery("");
    onPick(d.kind);
  };

  return (
    <>
      <button
        ref={button}
        type="button"
        className={`w-picker-btn${className ? ` ${className}` : ""}`}
        title={title}
        disabled={!devices.some((d) => d.role === role)}
        onClick={() => setOpen(!open)}
      >
        {label}
      </button>
      {open && (
        <div ref={pop} className="w-picker" style={{ left: pos.left, top: pos.top, maxHeight: pos.maxH }}>
          <input
            className="w-picker-search"
            autoFocus
            placeholder={role === "effect" ? "Search effects…" : "Search instruments…"}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              e.stopPropagation();
              if (e.key === "Escape") setOpen(false);
              else if (e.key === "ArrowDown") {
                e.preventDefault();
                setActive((a) => Math.min(flat.length - 1, a + 1));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setActive((a) => Math.max(0, a - 1));
              } else if (e.key === "Enter") pick(flat[active]);
            }}
          />
          <div className="w-picker-list">
            {flat.length === 0 && <div className="w-picker-empty">Nothing matches.</div>}
            {groups.map(([cat, ds]) => (
              <div key={cat}>
                <div className="w-picker-cat">{cat}</div>
                {ds.map((d) => {
                  const i = flat.indexOf(d);
                  return (
                    <div
                      key={d.kind}
                      className={`w-picker-item${i === active ? " is-active" : ""}${d.kind === current ? " is-current" : ""}`}
                      title={d.description}
                      onPointerEnter={() => setActive(i)}
                      onClick={() => pick(d)}
                    >
                      <span>{d.name}</span>
                      <span className="w-picker-desc">{d.description}</span>
                    </div>
                  );
                })}
              </div>
            ))}
          </div>
        </div>
      )}
    </>
  );
}
