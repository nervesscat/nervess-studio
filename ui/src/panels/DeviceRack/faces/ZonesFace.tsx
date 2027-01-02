import { onAnotherSong } from "../../../lib/anotherSong";
import { useMemo, useState } from "react";
import type { Id, ParamInfo } from "../../../api/types";
import { NumberDrag, ParamControl, Select } from "../../../components";
import { useStudio } from "../../../store";
import { groupParams } from "../helpers";
import { isBlackKey, parsePitch, pitchName } from "../../PianoRoll/geometry";
import { isSourceDrag, readDrop, resolveDrop } from "./drop";
import { libraryDrop } from "./soundfont";
import { baseName, fileName } from "./pads";
import type { FaceProps } from "./types";
import { dragZoneEdge, dropZoneCommands, editOpcodeCommand, editZoneCommand, opcode, parseOpcodes, zoneFormat, zonesOf, type Zone, type ZoneEdge, type ZoneFormat } from "./zones";

/** Pixels per key across the map, and the map's height (velocity 0 at the bottom). */
const KEY_W = 5;
const MAP_H = 84;
const KEYS_H = 14;
const WIDTH = 128 * KEY_W;

/** The selected zone's data key per device: UI state only. */
const selection = new Map<Id, string>();
onAnotherSong(() => selection.clear());

const LOOP_MODES = ["", "no_loop", "one_shot", "loop_continuous", "loop_sustain"] as const;
const LOOP_LABELS = ["Sample's own", "No loop", "One shot", "Loop", "Loop while held"];
const TRIGGERS = ["attack", "release", "first", "legato"] as const;
const TRIGGER_LABELS = ["Attack", "Release", "First", "Legato"];

const velY = (v: number) => MAP_H - ((v + 1) / 128) * MAP_H;

/**
 * A sampler's zone map: keys across, velocity up, every zone a rectangle with a mark on its
 * root key. Click a zone to select it and edit its ranges, root, tune, volume and pan (and on
 * the multisampler, its loop and trigger); every edit rewrites that zone's one data entry.
 * Drag the selected zone's edges to change its keys and velocities.
 * Drop samples on a key to make zones there (Alt spreads one over the free keys around it).
 */
export function ZonesFace(props: FaceProps) {
  const format = zoneFormat(props.device.kind);
  if (!format) return null;
  return <ZoneMap {...props} format={format} />;
}

function ZoneMap({ device, info, value, set, usual, control: rackControl, format }: FaceProps & { format: ZoneFormat }) {
  const run = useStudio((s) => s.run);
  const setError = useStudio((s) => s.setError);
  const data = useMemo(() => device.data ?? {}, [device.data]);
  const stored = useMemo(() => zonesOf(format, data), [format, data]);
  // The zone whose edge is being dragged, as it would be if let go now.
  const [dragged, setDragged] = useState<Zone | null>(null);
  const zones = dragged ? stored.map((z) => (z.key === dragged.key ? dragged : z)) : stored;
  const [sel, setSelState] = useState<string | null>(() => selection.get(device.id) ?? null);
  const [over, setOver] = useState<number | null>(null);
  const select = (key: string | null) => {
    if (key) selection.set(device.id, key);
    else selection.delete(device.id);
    setSelState(key);
  };
  const zone = zones.find((z) => z.key === sel) ?? null;
  const remove = () => zone && void run({ type: "set_device_data", device: device.id, key: zone.key, value: "" }).then(() => select(null));
  const sfz = format.prefix === "region.";
  const source = sfz ? data.sfz : data.folder;

  const keyAt = (e: React.DragEvent) => {
    const r = e.currentTarget.getBoundingClientRect();
    return Math.max(0, Math.min(127, Math.floor(((e.clientX - r.left) / r.width) * 128)));
  };

  const edit = (z: Zone, patch: Partial<Zone>) => void run(editZoneCommand(device.id, format, data[z.key] ?? "", { ...z, ...patch }));
  const editOp = (z: Zone, set: Record<string, string | undefined>) => void run(editOpcodeCommand(device.id, z.key, data[z.key] ?? "", set));

  const edgeAt = (e: React.PointerEvent, edge: ZoneEdge) => {
    const r = (e.currentTarget as SVGElement).ownerSVGElement!.getBoundingClientRect();
    return edge === "lo" || edge === "hi" ? Math.floor((e.clientX - r.left) / KEY_W) : Math.round((1 - (e.clientY - r.top) / MAP_H) * 128) - (edge === "velHi" ? 1 : 0);
  };
  /** One edge of the selected zone: a strip a little wider than its line, past the zone so that a zone of one key has both. */
  const handle = (z: Zone, edge: ZoneEdge, x: number, y: number, w: number, h: number) => (
    <rect
      key={edge}
      className={`fx-zone-edge is-${edge}`}
      x={x}
      y={y}
      width={w}
      height={h}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        setDragged(z);
      }}
      onPointerMove={(e) => dragged && setDragged(dragZoneEdge(z, edge, edgeAt(e, edge)))}
      onPointerUp={() => {
        const was = stored.find((s) => s.key === z.key);
        if (dragged && was && dragged[edge] !== was[edge]) edit(was, { [edge]: dragged[edge] });
        setDragged(null);
      }}
      onPointerCancel={() => setDragged(null)}
    />
  );

  const control = (p: ParamInfo) => rackControl?.(p, 24) ?? <ParamControl key={p.id} param={p} value={value(p)} size={24} usual={usual?.(p)} onCommit={(v) => set(p, v)} />;

  const field = (label: string, v: number, onCommit: (v: number) => void, opts: { min?: number; max?: number; step?: number; format?: (v: number) => string; parse?: (text: string) => number } = {}) => (
    <label className="fx-zone-field">
      <span>{label}</span>
      <NumberDrag value={v} min={opts.min ?? 0} max={opts.max ?? 127} step={opts.step ?? 1} format={opts.format} parse={opts.parse} width={44} title={label} onCommit={onCommit} />
    </label>
  );
  const keyField = (label: string, v: number, onCommit: (v: number) => void) => field(label, v, onCommit, { format: (n) => `${pitchName(Math.round(n))}`, parse: parsePitch });

  const ops = zone && sfz ? parseOpcodes(data[zone.key] ?? "") : [];
  const loopMode = opcode(ops, "loop_mode") ?? opcode(ops, "loopmode") ?? "";
  const trigger = opcode(ops, "trigger") ?? "attack";
  const frames = (k: string) => {
    const n = Number(opcode(ops, k));
    return Number.isFinite(n) ? n : 0;
  };

  return (
    <div className="fx-face fx-zones-face">
      <div className="fx-zones-main">
        <div className="fx-zones-bar">
          {zones.length > 0 && <span className="fx-zones-count">{`${zones.length} ${zones.length === 1 ? "zone" : "zones"}`}</span>}
          {source && (
            <span className="fx-zones-source" title={source}>
              + {sfz ? "SFZ" : "folder"} {baseName(source)}
            </span>
          )}
          <span className="fx-zones-hint">{zones.length || !sfz ? "Drop samples on a key (Alt: fill the gap)" : "Drop samples on a key, or a SoundFont or SFZ file"}</span>
        </div>
        <div
          className={`fx-zones-map${over !== null ? " is-over" : ""}`}
          style={{ width: WIDTH }}
          onDragOver={(e) => {
            if (!isSourceDrag(e.dataTransfer)) return;
            e.preventDefault();
            e.dataTransfer.dropEffect = "copy";
            const k = keyAt(e);
            if (k !== over) setOver(k);
          }}
          onDragLeave={(e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && setOver(null)}
          onDrop={(e) => {
            setOver(null);
            // A SoundFont or SFZ is the device's library: the card takes it.
            if (!isSourceDrag(e.dataTransfer) || libraryDrop(e.dataTransfer)) return;
            e.preventDefault();
            const key = keyAt(e);
            const split = e.altKey;
            const read = readDrop(e.dataTransfer);
            void resolveDrop(read, setError).then(async (paths) => {
              const files = paths.filter((p) => !/[\\/]$/.test(p));
              if (!files.length) return;
              const cmds = dropZoneCommands(device.id, format, data, key, files, split);
              await run(...cmds);
              const last = cmds[cmds.length - 1]?.key;
              if (typeof last === "string") select(last);
            });
          }}
        >
          <svg
            width={WIDTH}
            height={MAP_H + KEYS_H}
            className="fx-zones-svg"
            role="img"
            aria-label={`${info.name} zone map`}
            tabIndex={0}
            // The zone picked here, not the device it is in.
            onKeyDown={(e) => {
              if (e.key !== "Delete" && e.key !== "Backspace") return;
              e.preventDefault();
              e.stopPropagation();
              if (zone) remove();
            }}
          >
            {Array.from({ length: 11 }, (_, o) => (
              <line key={o} className="fx-zones-octave" x1={o * 12 * KEY_W} x2={o * 12 * KEY_W} y1={0} y2={MAP_H} />
            ))}
            {zones.map((z) => {
              const x = z.lo * KEY_W;
              const w = (z.hi - z.lo + 1) * KEY_W;
              const y = velY(z.velHi);
              const h = velY(z.velLo - 1) - y;
              return (
                <g key={z.key} className={`fx-zone${z.key === sel ? " is-selected" : ""}`} onClick={() => select(z.key)}>
                  <title>{`${z.key.slice(format.prefix.length)}: ${pitchName(z.lo)}–${pitchName(z.hi)}, velocity ${z.velLo}–${z.velHi}, root ${pitchName(z.root)}\n${z.sample}`}</title>
                  <rect x={x + 0.5} y={y + 0.5} width={Math.max(1, w - 1)} height={Math.max(1, h - 1)} rx={1} />
                  <line className="fx-zone-root" x1={(z.root + 0.5) * KEY_W} x2={(z.root + 0.5) * KEY_W} y1={y + 1} y2={y + h - 1} />
                  {w >= 30 && h >= 12 && (
                    <text x={x + 3} y={y + 10}>
                      {baseName(z.sample).slice(0, Math.floor(w / 6))}
                    </text>
                  )}
                </g>
              );
            })}
            {zone &&
              (() => {
                const x = zone.lo * KEY_W;
                const w = (zone.hi - zone.lo + 1) * KEY_W;
                const y = velY(zone.velHi);
                const h = velY(zone.velLo - 1) - y;
                return [handle(zone, "velHi", x, y - 2, w, 6), handle(zone, "velLo", x, y + h - 4, w, 6), handle(zone, "lo", x - 5, y, 7, h), handle(zone, "hi", x + w - 2, y, 7, h)];
              })()}
            {over !== null && <rect className="fx-zones-drop" x={over * KEY_W} y={0} width={KEY_W} height={MAP_H} />}
            {Array.from({ length: 128 }, (_, k) => (
              <rect key={k} className={`fx-zones-key${isBlackKey(k) ? " is-black" : ""}${zone && k >= zone.lo && k <= zone.hi ? " is-in" : ""}`} x={k * KEY_W} y={MAP_H + 1} width={KEY_W - 0.5} height={isBlackKey(k) ? KEYS_H * 0.6 : KEYS_H - 1} />
            ))}
          </svg>
        </div>
        <div className="fx-zones-octaves" style={{ width: WIDTH }}>
          {Array.from({ length: 11 }, (_, o) => (
            <span key={o} style={{ left: o * 12 * KEY_W }}>
              C{o - 1}
            </span>
          ))}
        </div>
      </div>
      <section className="fx-zone-edit" aria-label="Zone settings">
        {!zone && zones.length > 0 && <div className="fx-panel-name">Click a zone to edit it</div>}
        {zone && (
          <>
            <div className="fx-panel-name">
              {zone.key.slice(format.prefix.length)}
              <button type="button" className="fx-pad-clear" title="Delete this zone" onClick={remove}>
                ✕
              </button>
            </div>
            <div className="fx-pad-path" title={zone.sample}>
              {fileName(zone.sample)}
            </div>
            <div className="fx-zone-fields">
              {keyField("Low", zone.lo, (v) => edit(zone, { lo: v }))}
              {keyField("High", zone.hi, (v) => edit(zone, { hi: v }))}
              {keyField("Root", zone.root, (v) => edit(zone, { root: v }))}
              {field("Vel lo", zone.velLo, (v) => edit(zone, { velLo: v }))}
              {field("Vel hi", zone.velHi, (v) => edit(zone, { velHi: v }))}
              {field("Tune", zone.tune, (v) => edit(zone, { tune: v }), { min: -48, max: 48, step: 0.01, format: (n) => `${n > 0 ? "+" : ""}${n.toFixed(2)} st` })}
              {field("Volume", zone.volume, (v) => edit(zone, { volume: v }), { min: sfz ? -144 : -60, max: 24, step: 0.1, format: (n) => `${n.toFixed(1)} dB` })}
              {field("Pan", zone.pan, (v) => edit(zone, { pan: v }), { min: -1, max: 1, step: 0.01, format: (n) => (Math.abs(n) < 0.005 ? "C" : `${n < 0 ? "L" : "R"}${Math.round(Math.abs(n) * 100)}`) })}
            </div>
            {sfz && (
              <div className="fx-zone-fields">
                <label className="fx-zone-field">
                  <span>Loop</span>
                  <Select value={Math.max(0, LOOP_MODES.indexOf(loopMode as never))} options={LOOP_LABELS.map((label, i) => ({ value: i, label }))} title="Loop mode" width={96} onChange={(i) => editOp(zone, { loop_mode: LOOP_MODES[i] || undefined, loopmode: undefined })} />
                </label>
                {field("Loop start", frames("loop_start"), (v) => editOp(zone, { loop_start: String(Math.round(v)) }), { max: 1e9 })}
                {field("Loop end", frames("loop_end"), (v) => editOp(zone, { loop_end: v > 0 ? String(Math.round(v)) : undefined }), { max: 1e9 })}
                <label className="fx-zone-field">
                  <span>Trigger</span>
                  <Select value={Math.max(0, TRIGGERS.indexOf(trigger as never))} options={TRIGGER_LABELS.map((label, i) => ({ value: i, label }))} title="Trigger" width={72} onChange={(i) => editOp(zone, { trigger: i === 0 ? undefined : TRIGGERS[i] })} />
                </label>
              </div>
            )}
          </>
        )}
      </section>
      {info.params.length > 0 && (
        <div className="fx-zones-params">
          {groupParams(info.params).map((g) => (
            <section key={g.name || "_"} className="fx-zones-group">
              <div className="fx-panel-name">{g.name || "Output"}</div>
              <div className="fx-pad-knobs">{g.params.map(control)}</div>
            </section>
          ))}
        </div>
      )}
    </div>
  );
}
