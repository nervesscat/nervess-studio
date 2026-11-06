import { useEffect, useMemo, useRef, useState } from "react";
import { THEMES } from "./theme";
import { addDevice, defaultTarget } from "../lib/devices";
import { SNAP_OPTIONS } from "../lib/time";
import { formatCombo, listShortcuts } from "../shortcuts";
import { useStudio } from "../store";
import { focusArea } from "./focus";
import { fuzzyFilter } from "./fuzzy";

interface Entry {
  id: string;
  label: string;
  group: string;
  keys?: string[];
  run: () => void;
}

/** Ctrl+K: every action, device, track and snap setting by name. */
export function CommandPalette() {
  const open = useStudio((s) => s.dialog === "palette");
  const setDialog = useStudio((s) => s.setDialog);
  const devices = useStudio((s) => s.devices);
  const tracks = useStudio((s) => s.project?.tracks);
  const markers = useStudio((s) => s.project?.markers);
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (open) {
      setQuery("");
      setIndex(0);
    }
  }, [open]);

  const entries = useMemo<Entry[]>(() => {
    if (!open) return [];
    const st = useStudio.getState;
    const out: Entry[] = [];
    const seen = new Set<string>();
    for (const { scope, def } of listShortcuts()) {
      if (def.label === "Command palette" || seen.has(def.label)) continue;
      seen.add(def.label);
      const keys = Array.isArray(def.keys) ? def.keys : [def.keys];
      out.push({
        id: `sc:${scope}:${def.label}`,
        label: def.label,
        group: def.group ?? scope,
        keys,
        run: () => def.run(new KeyboardEvent("keydown")),
      });
    }
    for (const d of devices) {
      out.push({
        id: `dev:${d.kind}`,
        label: `Add ${d.role === "instrument" ? "instrument" : "effect"}: ${d.name}`,
        group: d.category || (d.role === "instrument" ? "Instruments" : "Effects"),
        run: () => void addDevice({ kind: d.kind, role: d.role }, defaultTarget(d.role)),
      });
    }
    for (const t of tracks ?? []) {
      out.push({
        id: `trk:${t.id}`,
        label: `Go to track: ${t.name}`,
        group: "Tracks",
        run: () => {
          st().select({ selectedTrack: t.id });
          focusArea("playlist");
        },
      });
    }
    for (const m of markers ?? []) {
      out.push({ id: `mk:${m.id}`, label: `Go to marker: ${m.name}`, group: "Markers", run: () => void st().seek(m.beat) });
    }
    for (const t of THEMES) {
      out.push({ id: `theme:${t.id}`, label: `Theme: ${t.name}`, group: t.description, run: () => st().setUi({ theme: t.id }) });
    }
    for (const o of SNAP_OPTIONS) {
      out.push({ id: `snap:${o.id}`, label: `Snap: ${o.label}`, group: "Snap", run: () => st().setUi({ snap: o.id }) });
    }
    return out;
  }, [open, devices, tracks, markers]);

  const shown = useMemo(() => fuzzyFilter(entries, query, (e) => `${e.label} ${e.group}`), [entries, query]);
  const cur = Math.min(index, Math.max(0, shown.length - 1));

  useEffect(() => {
    listRef.current?.children[cur]?.scrollIntoView({ block: "nearest" });
  }, [cur]);

  if (!open) return null;
  const close = () => setDialog(null);
  const runEntry = (e: Entry | undefined) => {
    if (!e) return;
    close();
    // After the palette is gone, so focus-dependent actions see the studio's focus.
    requestAnimationFrame(() => e.run());
  };

  return (
    <div className="overlay palette-overlay" onPointerDown={close}>
      <div className="palette" onPointerDown={(e) => e.stopPropagation()}>
        <input
          className="palette-input"
          autoFocus
          placeholder="Type an action, device, track…"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setIndex(0);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") setIndex(Math.min(shown.length - 1, cur + 1));
            else if (e.key === "ArrowUp") setIndex(Math.max(0, cur - 1));
            else if (e.key === "Enter") runEntry(shown[cur]);
            else if (e.key === "Escape") close();
            else return;
            e.preventDefault();
            e.stopPropagation();
          }}
        />
        <div className="palette-list" ref={listRef}>
          {shown.map((e, i) => (
            <div
              key={e.id}
              className={`palette-item${i === cur ? " is-cursor" : ""}`}
              onPointerMove={() => i !== cur && setIndex(i)}
              onClick={() => runEntry(e)}
            >
              <span className="palette-label">{e.label}</span>
              <span className="palette-group">{e.group}</span>
              {e.keys && <kbd>{formatCombo(e.keys[0])}</kbd>}
            </div>
          ))}
          {shown.length === 0 && <div className="muted">Nothing matches.</div>}
        </div>
      </div>
    </div>
  );
}
