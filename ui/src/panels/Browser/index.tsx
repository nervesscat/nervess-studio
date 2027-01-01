import { useEffect, useMemo, useRef, useState } from "react";
import type { DeviceInfoWithPresets } from "../../api/types";
import { addDevice, defaultTarget, presetParams, setDevicePayload, type DevicePayload } from "../../lib/devices";
import { useStudio } from "../../store";
import { bestMatch, buildRows, formatLabel, parentRow, stepRow, type Row } from "./tree";
import { Samples } from "./Samples";
import { SampleBrowser } from "../SampleBrowser";
import { Soundbanks } from "../Soundbanks";
import { browserRowMenu } from "./menu";
import { openContextMenu } from "../../overlays/ContextMenu";
import "./browser.css";

const BROWSE_MS = 800;
const lastBrowse = new Map<string, number>();
/** A taste event at most once per `BROWSE_MS` for the same thing. */
function browseNote(what: string, detail: Record<string, unknown>, key: string) {
  const now = Date.now();
  if (now - (lastBrowse.get(key) ?? -Infinity) < BROWSE_MS) return;
  lastBrowse.set(key, now);
  useStudio.getState().note(what, detail);
}

/** The device browser: instruments and effects by category, presets, search, drag to add. */
export function Browser() {
  const devices = useStudio((s) => s.devices);
  const project = useStudio((s) => s.project);
  const selectedTrack = useStudio((s) => s.selectedTrack);
  const selectedDevice = useStudio((s) => s.selectedDevice);
  const [query, setQuery] = useState("");
  const [tab, setTab] = useState<"devices" | "samples" | "soundbanks">(() => {
    try {
      const t = localStorage.getItem("nervess.browserTab");
      return t === "samples" || t === "soundbanks" ? t : "devices";
    } catch {
      return "devices";
    }
  });
  const showTab = (t: "devices" | "samples" | "soundbanks") => {
    setTab(t);
    try {
      localStorage.setItem("nervess.browserTab", t);
    } catch {
      /* private mode */
    }
  };
  const [flipped, setFlipped] = useState<Set<string>>(new Set());
  const [cursor, setCursor] = useState<string | null>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const rows = useMemo(() => buildRows(devices, query, flipped), [devices, query, flipped]);
  const best = useMemo(() => (query.trim() ? bestMatch(rows, query) : null), [rows, query]);
  const current = rows.find((r) => r.key === cursor) ?? null;
  const shownInfo: DeviceInfoWithPresets | undefined = current?.info;

  // The device the selection points at, to apply presets to it in place.
  const selected = useMemo(() => {
    if (!project || selectedDevice === null) return null;
    for (const t of project.tracks) {
      if (t.instrument?.id === selectedDevice) return t.instrument;
      const fx = t.bus.effects.find((d) => d.id === selectedDevice);
      if (fx) return fx;
    }
    return project.master.effects.find((d) => d.id === selectedDevice) ?? null;
  }, [project, selectedDevice]);

  useEffect(() => {
    listRef.current?.querySelector(".br-row.is-cursor")?.scrollIntoView({ block: "nearest" });
  }, [cursor]);

  const toggle = (key: string) =>
    setFlipped((f) => {
      const n = new Set(f);
      if (n.has(key)) n.delete(key);
      else n.add(key);
      return n;
    });

  const moveTo = (r: Row | null) => {
    if (!r) return;
    setCursor(r.key);
    if (r.type === "device" && r.info) browseNote("device_browse", { kind: r.info.kind }, r.key);
    if (r.type === "preset" && r.info) browseNote("preset_browse", { kind: r.info.kind, preset: r.preset }, r.key);
  };

  /** A preset on the selected device of the same kind applies in place; anything else adds. */
  const activate = (r: Row, replace = false) => {
    if (r.type === "section" || r.type === "category") return toggle(r.key);
    if (!r.info) return;
    if (r.type === "preset" && selected && selected.kind === r.info.kind) {
      const params = presetParams(r.info, r.preset);
      if (params) {
        void useStudio.getState().run({ type: "set_params", device: selected.id, params });
        useStudio.getState().note("preset_load", { device: selected.id, kind: r.info.kind, preset: r.preset });
      }
      return;
    }
    const payload: DevicePayload = { kind: r.info.kind, role: r.role, preset: r.preset };
    void addDevice(payload, defaultTarget(r.role, replace));
  };

  /** Right-click: where to add it, or apply the preset to the selected device. */
  const openMenu = (e: React.MouseEvent, r: Row) => {
    e.preventDefault();
    moveTo(r);
    const t = project?.tracks.find((x) => x.id === selectedTrack);
    const items = browserRowMenu(
      r,
      {
        track: t ? { id: t.id, name: t.name, kind: t.kind, hasInstrument: !!t.instrument } : null,
        device: selected ? { id: selected.id, kind: selected.kind, name: selected.name || selected.kind } : null,
      },
      {
        add: (target) => r.info && void addDevice({ kind: r.info.kind, role: r.role, preset: r.preset }, target),
        applyPreset: () => activate(r),
        toggle: () => toggle(r.key),
      },
    );
    openContextMenu(e.clientX, e.clientY, items);
  };

  const onKey = (e: React.KeyboardEvent) => {
    const r = current;
    switch (e.key) {
      case "ArrowDown":
        moveTo(stepRow(rows, cursor, 1));
        break;
      case "ArrowUp":
        moveTo(stepRow(rows, cursor, -1));
        break;
      case "ArrowRight":
        if (r && r.type !== "preset" && !r.open) toggle(r.key);
        else moveTo(stepRow(rows, cursor, 1));
        break;
      case "ArrowLeft":
        if (r && r.open && r.type !== "preset") toggle(r.key);
        else if (r) moveTo(parentRow(rows, r));
        break;
      case "Enter":
        if (r) activate(r, e.shiftKey);
        break;
      default:
        return;
    }
    e.preventDefault();
    e.stopPropagation();
  };

  const target = (() => {
    const t = project?.tracks.find((x) => x.id === selectedTrack);
    const role = current?.role ?? "instrument";
    if (role === "effect") return t ? `goes on ${t.name}` : "goes on the master";
    return t && t.kind === "instrument" && !t.instrument ? `goes on ${t.name}` : "gets a new track";
  })();

  const tabs = (
    <div className="panel-title br-tabs">
      <button className={`br-tab${tab === "devices" ? " on" : ""}`} onClick={() => showTab("devices")}>
        Devices
      </button>
      <button className={`br-tab${tab === "samples" ? " on" : ""}`} onClick={() => showTab("samples")} data-testid="browser-tab-samples">
        Samples
      </button>
      <button className={`br-tab${tab === "soundbanks" ? " on" : ""}`} onClick={() => showTab("soundbanks")} data-testid="browser-tab-soundbanks">
        Banks
      </button>
    </div>
  );

  if (tab === "soundbanks")
    return (
      <div className="panel br">
        {tabs}
        <Soundbanks />
      </div>
    );

  if (tab === "samples")
    return (
      <div className="panel br">
        {tabs}
        <SampleBrowser />
      </div>
    );

  return (
    <div className="panel br">
      {tabs}
      <div className="br-search">
        <input
          type="search"
          placeholder="Search devices and presets"
          aria-label="Search devices and presets"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" || e.key === "Enter") {
              if (best && e.key === "Enter") activate(best, e.shiftKey);
              else moveTo(rows.find((r) => r.type === "device" || r.type === "preset") ?? null);
              listRef.current?.focus();
              e.preventDefault();
            }
            if (e.key === "Escape") setQuery("");
            e.stopPropagation();
          }}
        />
      </div>
      <div
        className="br-list"
        ref={listRef}
        tabIndex={0}
        onKeyDown={onKey}
        data-hint="Double-click or Enter: add (an instrument on a new or the selected empty track, an effect on the selected track) · Shift+Enter: replace the selected track's instrument · Drag onto a track"
      >
        {devices.length === 0 && <div className="muted">Loading devices…</div>}
        {devices.length > 0 && rows.length === 0 && <div className="muted">No devices match “{query}”.</div>}
        {rows.map((r) => {
          const draggable = r.type === "device" || r.type === "preset";
          const applies = r.type === "preset" && selected?.kind === r.info?.kind;
          return (
            <div
              key={r.key}
              className={`br-row br-${r.type}${r.key === cursor ? " is-cursor" : ""}${applies ? " applies" : ""}`}
              style={{ paddingLeft: 4 + r.depth * 12 }}
              draggable={draggable}
              onDragStart={(e) => {
                if (!r.info) return;
                setDevicePayload(e.dataTransfer, { kind: r.info.kind, role: r.role, preset: r.preset });
              }}
              onClick={() => {
                moveTo(r);
                if (r.type === "section" || r.type === "category") toggle(r.key);
              }}
              onDoubleClick={() => (r.type === "device" || r.type === "preset") && activate(r)}
              onContextMenu={(e) => openMenu(e, r)}
              title={
                r.type === "device"
                  ? `${r.info?.description ?? ""}\nDouble-click or Enter: add (it ${target}). Shift+Enter: replace the selected track's instrument. Drag onto a track.`
                  : r.type === "preset"
                    ? applies
                      ? "Click: apply to the selected device"
                      : "Double-click: add with this preset"
                    : undefined
              }
            >
              {r.type !== "preset" && (
                <span
                  className={`br-caret${r.open ? " open" : ""}${r.type === "device" && !r.count ? " none" : ""}`}
                  onClick={(e) => {
                    if (r.type !== "device") return;
                    e.stopPropagation();
                    toggle(r.key);
                  }}
                >
                  ▸
                </span>
              )}
              {r.type === "device" && <span className={`br-icon ${r.role}`}>{r.role === "instrument" ? "♪" : "fx"}</span>}
              <span className="br-label">{r.label}</span>
              {r === best && (
                <span className="br-enter" title="Enter in the search field adds this one">
                  ↵
                </span>
              )}
              {r.badge && <span className="br-badge">{r.badge}</span>}
              {r.count !== undefined && r.count > 0 && <span className="br-count">{r.count}</span>}
            </div>
          );
        })}
        <Samples query={query} />
      </div>
      <div className="br-info">
        {shownInfo ? (
          <>
            <div className="br-info-name">
              {shownInfo.name}
              {current?.preset && <span className="br-info-preset"> · {current.preset}</span>}
            </div>
            <div className="br-info-kind">
              {shownInfo.plugin &&
                `${formatLabel(shownInfo)}${shownInfo.plugin.vendor ? ` · ${shownInfo.plugin.vendor}` : ""}${shownInfo.plugin.version ? ` ${shownInfo.plugin.version}` : ""} · `}
              {shownInfo.kind} · {shownInfo.category} · {shownInfo.params.length} params
              {shownInfo.presets?.length ? ` · ${shownInfo.presets.length} ${shownInfo.presets.length === 1 ? "preset" : "presets"}` : ""}
            </div>
            <div className="br-info-desc">{shownInfo.description}</div>
          </>
        ) : (
          <div className="br-info-desc">Drag a device onto a track, or double-click it: {(current?.role ?? "instrument") === "effect" ? "an effect" : "an instrument"} {target}.</div>
        )}
      </div>
    </div>
  );
}
