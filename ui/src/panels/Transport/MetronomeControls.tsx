import { useRef, useState } from "react";
import { api } from "../../api/client";
import type { ClickSound } from "../../api/types";
import { NumberDrag, Popover, Select } from "../../components";
import { formatCombo } from "../../shortcuts";
import { useStudio } from "../../store";
import { Icon } from "../../components/Icon";

const st = useStudio.getState;
const SOUNDS: { value: ClickSound; label: string }[] = [
  { value: "click", label: "Click" },
  { value: "beep", label: "Beep" },
  { value: "wood", label: "Wood" },
];
const OUTPUTS = [
  { value: -1, label: "Master" },
  ...Array.from({ length: 8 }, (_, i) => ({ value: i * 2, label: `Cue ${i * 2 + 1}-${i * 2 + 2}` })),
];

/** The metronome toggle and its settings (the project's `metronome`, via `set_metronome`). */
export function MetronomeControls() {
  const m = useStudio((s) => s.project?.metronome);
  const countIn = useStudio((s) => s.io?.settings.count_in);
  const preRoll = useStudio((s) => s.io?.settings.pre_roll_bars);
  const [open, setOpen] = useState(false);
  const anchor = useRef<HTMLButtonElement>(null);
  if (!m) return null;
  const set = st().setMetronome;
  return (
    <>
      <button className={`tp-btn${m.enabled ? " on" : ""}`} aria-label="Metronome" title={`Metronome (${formatCombo("Ctrl+M")})`} aria-pressed={m.enabled} onClick={() => void st().toggleMetronome()}>
        <Icon name="metronome" />
      </button>
      <button ref={anchor} className={`tp-btn tp-drop${open ? " on" : ""}`} title="Metronome settings" aria-label="Metronome settings" onClick={() => setOpen(!open)}>
        <Icon name="chevronDown" size={10} />
      </button>
      <Popover anchor={anchor} open={open} onClose={() => setOpen(false)} title="Metronome">
        <span className="w-pop-label">Volume</span>
        <div className="w-pop-row">
          <NumberDrag value={m.volume_db} min={-60} max={6} step={0.5} width={52} format={(v) => `${v.toFixed(1)} dB`} parse={(t) => parseFloat(t)} onCommit={(volume_db) => void set({ volume_db })} />
        </div>
        <span className="w-pop-label">Sound</span>
        <Select<ClickSound> value={m.sound} options={SOUNDS} width={80} onChange={(sound) => void set({ sound })} />
        <span className="w-pop-label">Accent</span>
        <label className="w-pop-row">
          <input type="checkbox" checked={m.accent} onChange={(e) => void set({ accent: e.target.checked })} />
          Accent the downbeat
        </label>
        <span className="w-pop-label">Count-in</span>
        <div className="w-pop-row">
          <NumberDrag value={m.count_in_bars} min={0} max={8} step={1} width={30} onCommit={(count_in_bars) => void set({ count_in_bars })} />
          <span className="w-pop-label">bars</span>
          {countIn !== undefined && (
            <label className="w-pop-row" title="Count in before recording starts">
              <input type="checkbox" checked={countIn} onChange={(e) => void st().ioCall(() => api.io.settings({ count_in: e.target.checked }))} />
              before recording
            </label>
          )}
        </div>
        {preRoll !== undefined && (
          <>
            <span className="w-pop-label">Pre-roll</span>
            <div className="w-pop-row" title="Recording from a stop plays this many bars of the song first (instead of the count-in) and keeps what is played from the record point">
              <NumberDrag value={preRoll} min={0} max={16} step={1} width={30} onCommit={(pre_roll_bars) => void st().ioCall(() => api.io.settings({ pre_roll_bars }))} />
              <span className="w-pop-label">bars{preRoll > 0 ? " (replaces the count-in)" : ""}</span>
            </div>
          </>
        )}
        <span className="w-pop-label">When</span>
        <label className="w-pop-row">
          <input type="checkbox" checked={m.only_while_recording} onChange={(e) => void set({ only_while_recording: e.target.checked })} />
          Only while recording
        </label>
        <span className="w-pop-label">Output</span>
        <Select<number>
          value={m.output.type === "master" ? -1 : m.output.first}
          options={OUTPUTS}
          width={90}
          title="Master, or its own output pair (a cue mix for headphones)"
          onChange={(v) => void set({ output: v < 0 ? { type: "master" } : { type: "cue", first: v } })}
        />
      </Popover>
    </>
  );
}
