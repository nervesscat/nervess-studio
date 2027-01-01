// The tempo lane under the arranger: the song's tempo and meter at the start, and each tempo or
// time signature change, as flags. Double-click empty space to add a change ("140" or "7/8"),
// double-click a flag to edit it, drag a change to move it (tempo on beats, meter on bars; Alt:
// free), right-click a change to remove it. Each edit is one undo step.

import { useMemo, useRef, useState } from "react";
import type { Command, MeterChange, TempoChange } from "../../api/types";
import { barAt, meterRuns, snapToBar } from "../../lib/meter";
import type { TimeSig } from "../../lib/time";
import { tempoAt } from "../../lib/tempoHere";
import { beatToX, xToBeat, type View } from "./geometry";
import { flags, label, moveCommands, parseEntry, removeCommand, setCommand, TEMPO_H, type Flag } from "./tempoLane";
import { askText } from "../../overlays/questions";

interface Props {
  bpm: number;
  sig: TimeSig;
  tempos?: readonly TempoChange[];
  meters?: readonly MeterChange[];
  view: View;
  width: number;
  run: (...c: Command[]) => Promise<unknown>;
}

const FLAG_PX = 7;

export function TempoLane({ bpm, sig, tempos, meters, view, width, run }: Props) {
  const all = useMemo(() => flags(bpm, sig, tempos, meters), [bpm, sig, tempos, meters]);
  const runs = useMemo(() => meterRuns(sig, meters), [sig, meters]);
  const laneRef = useRef<HTMLDivElement>(null);
  const drag = useRef<{ flag: Flag; x0: number; moved: boolean } | null>(null);
  const [preview, setPreview] = useState<{ flag: Flag; beat: number } | null>(null);

  const beatOf = (e: { clientX: number }) => xToBeat(e.clientX - (laneRef.current?.getBoundingClientRect().left ?? 0), view);
  const snapped = (f: Flag, beat: number, free: boolean) => {
    if (free) return Math.max(0, Math.round(beat * 1000) / 1000);
    return f.kind === "meter" ? snapToBar(runs, beat, true) : Math.max(0, Math.round(beat));
  };

  const ask = async (title: string, value: string) => {
    const text = await askText(title, value, "Set", "Beats per minute such as 92.5, or a time signature such as 7/8", (typed) => {
      if (!parseEntry(typed)) throw new Error("Type a tempo from 20 to 999, or a time signature like 7/8");
    });
    return text === null ? null : parseEntry(text);
  };

  const add = async (e: React.MouseEvent) => {
    const beat = snapToBar(runs, beatOf(e), true);
    // The tempo playing there, which a change before this bar may have set.
    const now = tempoAt({ tempo_bpm: bpm, time_signature: sig, tempo_changes: tempos ? [...tempos] : [] }, beat).bpm;
    const entry = await ask(`Tempo or time signature from bar ${barAt(runs, beat).bar}`, String(now));
    if (entry) void run(setCommand(entry, beat));
  };
  const edit = (f: Flag) => async (e: React.MouseEvent) => {
    e.stopPropagation();
    const value = f.kind === "meter" ? `${f.sig[0]}/${f.sig[1]}` : String(f.bpm);
    const entry = await ask(f.kind === "start" ? "Tempo or time signature at the start" : "Tempo or time signature", value);
    if (!entry) return;
    const cmds = [setCommand(entry, f.beat)];
    // Typing a meter on a tempo flag (or the other way round) changes what the flag is.
    const swapped = f.kind !== "start" && ("bpm" in entry) !== (f.kind === "tempo");
    if (swapped) cmds.unshift(removeCommand(f)!);
    void run(...cmds);
  };

  const onDown = (f: Flag) => (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    drag.current = { flag: f, x0: e.clientX, moved: false };
  };
  const onMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d || d.flag.kind === "start") return;
    if (!d.moved && Math.abs(e.clientX - d.x0) < 4) return;
    d.moved = true;
    // As far as the pointer went, wherever on its label the flag is held.
    const to = xToBeat(beatToX(d.flag.beat, view) + e.clientX - d.x0, view);
    setPreview({ flag: d.flag, beat: snapped(d.flag, to, e.altKey) });
  };
  const onUp = () => {
    const d = drag.current;
    drag.current = null;
    const p = preview;
    setPreview(null);
    if (!d?.moved || !p) return;
    const cmds = moveCommands(d.flag, p.beat);
    if (cmds) void run(...cmds);
  };

  // A meter change on the same beat as a tempo change sits right of the tempo's flag.
  const shift = (f: Flag) => {
    const t = f.kind === "meter" ? all.find((o) => o.kind === "tempo" && o.beat === f.beat) : undefined;
    return t ? label(t).length * FLAG_PX + 12 : 0;
  };

  return (
    <div
      className="pl-tempo"
      ref={laneRef}
      style={{ width, height: TEMPO_H }}
      data-testid="tempo-lane"
      onPointerMove={onMove}
      onPointerUp={onUp}
      onPointerCancel={() => {
        drag.current = null;
        setPreview(null);
      }}
      onDoubleClick={add}
      title="Tempo and meter: double-click to add a change (140 or 7/8), drag to move, right-click to remove"
    >
      {all.map((f) => {
        const moving = preview && preview.flag === f;
        const x = beatToX(moving ? preview.beat : f.beat, view);
        if (x < -80 || x > width) return null;
        const text = label(f);
        return (
          <div
            key={`${f.kind}@${f.beat}`}
            className={`pl-tempo-flag ${f.kind}` + (moving ? " dragging" : "")}
            data-flag={text}
            style={{ left: x + shift(f) }}
            onPointerDown={onDown(f)}
            onDoubleClick={edit(f)}
            onContextMenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              const cmd = removeCommand(f);
              if (cmd) void run(cmd);
            }}
          >
            {text}
          </div>
        );
      })}
    </div>
  );
}
