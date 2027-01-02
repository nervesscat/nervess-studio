import { onAnotherSong } from "../../../lib/anotherSong";
import { useMemo, useState } from "react";
import type { Id, ParamInfo } from "../../../api/types";
import { ParamControl, Segmented } from "../../../components";
import { useStudio } from "../../../store";
import { pitchName } from "../../PianoRoll/geometry";
import type { FaceHint } from "./detect";
import { DrumFace } from "./DrumFace";
import { PatternGrid } from "./PatternGrid";
import { isSourceDrag, readDrop, resolveDrop } from "./drop";
import { baseName, chokeLabel, dataCommand, dropCommands, fileName, mpcOrder, padGlobals, padSource, samplerPads, type SamplerPad } from "./pads";
import { PlayPad, usePadPlay } from "./PlayPad";
import type { FaceProps } from "./types";

/** Pads or steps, and the selected pad, per device: UI state only. */
const views = new Map<Id, { tab: number; pad: number }>();
onAnotherSong(() => views.clear());

/**
 * A pad sampler's face: a 4×4 grid of pads (pad 1 bottom left, MPC style) showing what each
 * plays, its note and choke group. Pressing a pad plays it and selects it; the selected pad's
 * knobs show beside the grid. Drop a sample (from the browser, a path, or a desktop file) on a
 * pad to load it, several to fill the pads from there, a folder to load it as the kit. The
 * "Steps" tab is the drum machine step grid over the track's pattern clip; a device with its own
 * sequencer (synth.drummachine) also gets a "Pattern" tab for its built-in patterns.
 */
export function PadsFace(props: FaceProps & { pads?: FaceHint["pads"]; sequencer?: FaceHint["sequencer"] }) {
  const { device, info, value, set, usual, control: rackControl, pads: padNotes, sequencer } = props;
  const run = useStudio((s) => s.run);
  const setError = useStudio((s) => s.setError);
  const track = useStudio((s) => s.project?.tracks.find((t) => t.instrument?.id === device.id) ?? null);
  const [view, setViewState] = useState(() => views.get(device.id) ?? { tab: 0, pad: 1 });
  const setView = (v: Partial<typeof view>) => {
    const next = { ...view, ...v };
    views.set(device.id, next);
    setViewState(next);
  };
  const pads = useMemo(() => samplerPads(info.params, padNotes), [info.params, padNotes]);
  const globals = useMemo(() => padGlobals(info.params), [info.params]);
  const [over, setOver] = useState<number | "kit" | null>(null);
  const data = device.data ?? {};
  // A device with its own sequencer edits its patterns on a tab of their own; Steps is the
  // track's MIDI pattern clip.
  const tabs = sequencer ? ["Pads", "Pattern", "Steps"] : ["Pads", "Steps"];
  const selected = pads.find((p) => p.n === view.pad) ?? pads[0];

  const control = (p: ParamInfo) => rackControl?.(p, 24) ?? <ParamControl key={p.id} param={p} value={value(p)} size={24} usual={usual?.(p)} onCommit={(v) => set(p, v)} />;

  const play = usePadPlay(track?.id);

  const drop = (e: React.DragEvent, n: number | "kit") => {
    setOver(null);
    if (!isSourceDrag(e.dataTransfer)) return;
    e.preventDefault();
    e.stopPropagation();
    const read = readDrop(e.dataTransfer);
    void resolveDrop(read, setError).then((paths) => {
      if (!paths.length) return;
      const cmds = n === "kit" ? [dataCommand(device.id, "kit", paths[0])] : dropCommands(device, n, paths, pads.length);
      if (cmds.length) {
        void run(...cmds);
        // Its settings are what is wanted next.
        if (n !== "kit") setView({ pad: n });
      } else setError("Drop audio files on a pad, or a folder on a pad or the kit");
    });
  };
  const dragOver = (e: React.DragEvent, n: number | "kit") => {
    if (!isSourceDrag(e.dataTransfer)) return;
    e.preventDefault();
    e.stopPropagation();
    e.dataTransfer.dropEffect = "copy";
    if (over !== n) setOver(n);
  };

  const pad = (p: SamplerPad) => {
    const src = padSource(p, data, p.sound ? value(p.sound) : undefined);
    const choke = chokeLabel(p, p.choke ? value(p.choke) : undefined);
    const own = data[`pad.${p.n}`] ?? "";
    const clear = () => void (own && run(dataCommand(device.id, `pad.${p.n}`, "")));
    return (
      <div
        key={p.n}
        className={`fx-pad${p.n === selected?.n ? " is-selected" : ""}${over === p.n ? " is-over" : ""} from-${src.from}`}
        onDragOver={(e) => dragOver(e, p.n)}
        onDragLeave={() => over === p.n && setOver(null)}
        onDrop={(e) => drop(e, p.n)}
      >
        <PlayPad
          className="fx-pad-hit"
          aria-label={`Pad ${p.n}, ${src.label}, ${pitchName(p.note)}`}
          aria-pressed={p.n === selected?.n}
          title={`${own || src.label}\nPress to play and select. Drop a sample here to load it.`}
          note={p.note}
          play={play}
          onPress={() => setView({ pad: p.n })}
          onDelete={clear}
        >
          <span className="fx-pad-top">
            <span className="fx-pad-num">{p.n}</span>
            <span className="fx-pad-note">{pitchName(p.note)}</span>
            {choke && choke !== "None" && <span className="fx-pad-choke" title={`Choke group ${choke}`}>⊘{choke}</span>}
          </span>
          <span className="fx-pad-name">{src.label}</span>
        </PlayPad>
        {own && (
          <button type="button" className="fx-pad-clear" title={`Clear pad ${p.n} (back to ${data.kit ? "the kit" : "its Sound"})`} onClick={clear}>
            ✕
          </button>
        )}
      </div>
    );
  };

  return (
    <div className="fx-face fx-pads-face">
      <div className="fx-pads-head">
        <Segmented value={Math.min(view.tab, tabs.length - 1)} options={tabs} label={`${info.name} view`} showLabel={false} onChange={(tab) => setView({ tab })} />
        <div
          className={`fx-pads-kit${over === "kit" ? " is-over" : ""}`}
          title={data.kit ? `Kit: ${data.kit}` : "Drop a folder of samples here to load it as the kit"}
          onDragOver={(e) => dragOver(e, "kit")}
          onDragLeave={() => over === "kit" && setOver(null)}
          onDrop={(e) => drop(e, "kit")}
        >
          <span className="fx-pads-kit-label">Kit</span>
          <span className="fx-pads-kit-name">{data.kit ? baseName(data.kit) : "Drop a folder"}</span>
          {data.kit && (
            <button type="button" className="fx-pad-clear" title="Clear the kit" onClick={() => void run(dataCommand(device.id, "kit", ""))}>
              ✕
            </button>
          )}
        </div>
      </div>
      {tabs[view.tab] === "Steps" ? (
        <DrumFace {...props} pads={padNotes} />
      ) : tabs[view.tab] === "Pattern" && sequencer ? (
        <PatternGrid device={device} info={info} value={value} set={set} pads={pads} sequencer={sequencer} />
      ) : (
        <div className="fx-pads">
          {globals.length > 0 && <div className="fx-drums-globals">{globals.map(control)}</div>}
          <div className="fx-pads-grid" role="group" aria-label={`${info.name} pads`}>
            {mpcOrder(pads).map(pad)}
          </div>
          {selected && (
            <section className="fx-pad-edit" aria-label={`${selected.group} settings`}>
              <div className="fx-panel-name">
                {selected.group} · {pitchName(selected.note)}
              </div>
              <div className="fx-pad-path" title={data[`pad.${selected.n}`] || undefined}>
                {fileName(data[`pad.${selected.n}`] ?? "") || (data.kit ? "From the kit" : "Factory sound")}
              </div>
              {/* A sample of its own takes the place of the factory sound: that menu would do nothing. */}
              <div className="fx-pad-knobs">{selected.params.filter((p) => !(data[`pad.${selected.n}`] && p === selected.sound)).map(control)}</div>
            </section>
          )}
        </div>
      )}
    </div>
  );
}
