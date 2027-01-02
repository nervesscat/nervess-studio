import { useEffect, useMemo, useRef, useState } from "react";
import { THEMES } from "./theme";
import { addDevice, defaultTarget } from "../lib/devices";
import { SNAP_OPTIONS } from "../lib/time";
import { formatCombo, listShortcuts } from "../shortcuts";
import { useStudio } from "../store";
import { focusArea } from "./focus";
import { fuzzyFilter } from "./fuzzy";
import { loadRecent, recordRecent, withRecentFirst, withUsualFirst } from "../commands/recent";
import { devicePresetEntries, selectedPresetEntries, trackEntries, type PaletteEntry } from "../commands/paletteEntries";
import { macroEntries } from "../commands/macroEntries";
import { api } from "../api/client";
import { helpEntries } from "./menubar/help";
import { menuOnly } from "./menubar/MenuBar";
import { askText } from "../overlays/questions";
import { isItem } from "../overlays/ContextMenu/menu";
import { trackMenuOf } from "../panels/Playlist/openTrackMenu";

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
  const project = useStudio((s) => s.project);
  const selectedTrack = useStudio((s) => s.selectedTrack);
  const selectedDevice = useStudio((s) => s.selectedDevice);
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
    const act = (e: PaletteEntry): Entry => ({ id: e.id, label: e.label, group: e.group, run: () => void runAct(e) });
    out.push(...selectedPresetEntries(project, devices, selectedDevice).map(act));
    out.push(...trackEntries(project, selectedTrack).map(act));
    out.push(...macroEntries(project, selectedDevice, selectedTrack).map(act));
    out.push(...helpEntries().map(act));
    // Insert's tracks are here as "Add track: …".
    for (const m of menuOnly()) if (m.menu !== "Insert" && !out.some((e) => e.label === m.label)) out.push({ id: `menu:${m.menu}:${m.label}`, label: m.label, group: m.menu, run: m.run });
    out.push({ id: "dlg:audio", label: "Audio settings…", group: "File", run: () => st().setDialog("audio") });
    const track = tracks?.find((t) => t.id === selectedTrack);
    if (track) {
      const rename = async () => {
        const name = (await askText("Track name", track.name, "Rename"))?.trim();
        if (name && name !== track.name) void st().run({ type: "rename_track", track: track.id, name });
      };
      // What has a key, or is in the Track menu, is listed already.
      const listed = /^(Duplicate|Mute|Solo|Delete|Open instrument)/;
      for (const i of trackMenuOf(track, { rename }))
        if (isItem(i) && i.run && !i.disabled && !listed.test(i.label)) out.push({ id: `trkmenu:${i.label}`, label: i.label.startsWith("Colour all") ? i.label : `Track ${track.name}: ${i.label}`, group: "Tracks", run: i.run });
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
    // Last: there are many, and an empty query should show the actions first.
    out.push(...devicePresetEntries(devices).map(act));
    return out;
  }, [open, devices, tracks, markers, project, selectedTrack, selectedDevice]);

  // Opening the palette shows what was used last first, then what most people come for; typing ranks by match alone.
  const recent = useMemo(() => (open ? loadRecent() : []), [open]);
  const recentSet = useMemo(() => new Set(recent), [recent]);
  const shown = useMemo(
    () => fuzzyFilter(query.trim() ? entries : withRecentFirst(withUsualFirst(entries), recent), query, (e) => `${e.label} ${e.group}`),
    [entries, query, recent],
  );
  const cur = Math.min(index, Math.max(0, shown.length - 1));

  useEffect(() => {
    listRef.current?.children[cur]?.scrollIntoView({ block: "nearest" });
  }, [cur]);

  if (!open) return null;
  const close = () => setDialog(null);
  const runEntry = (e: Entry | undefined) => {
    if (!e) return;
    recordRecent(e.id);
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
              <span className="palette-group">{!query.trim() && recentSet.has(e.id) ? "Recent" : e.group}</span>
              {e.keys && <kbd>{formatCombo(e.keys[0])}</kbd>}
            </div>
          ))}
          {shown.length === 0 && <div className="palette-none muted">Nothing matches.</div>}
        </div>
      </div>
    </div>
  );
}

/** Runs a palette entry's action through the studio's commands. */
async function runAct(e: PaletteEntry) {
  const st = useStudio.getState();
  const a = e.act;
  if (a.do === "open") return void window.open(a.url, "_blank", "noopener");
  if (a.do === "addDevice") {
    await addDevice({ kind: a.kind, role: a.role, preset: a.preset }, defaultTarget(a.role));
    return;
  }
  if (a.do === "adjective") {
    await api.adjective(a.target, a.adjective, a.amount);
    st.note("macro", { ...a.target, adjective: a.adjective, amount: a.amount });
    return;
  }
  const created = await st.run(...a.commands);
  if (a.taste && created.length) st.note(a.taste.what, a.taste.detail);
  const id = created[0]?.[0];
  if (a.selectCreated === "track" && id !== undefined) {
    st.select({ selectedTrack: id });
    focusArea("playlist");
  }
}
