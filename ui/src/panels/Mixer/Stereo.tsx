import type { Bus, Id } from "../../api/types";
import { Knob, Toggle } from "../../components";
import { useStudio } from "../../store";

const pct = (w: number) => `${Math.round(w * 100)}%`;
const dbText = (v: number) => `${v > 0 ? "+" : ""}${v.toFixed(1)} dB`;

/** The strip's own stages: input trim and polarity (before the inserts), width and mono (after them). The master has mono only: the whole mix in mono. */
export function Stereo({ track, name, bus }: { track: Id | null; name: string; bus: Bus }) {
  const run = useStudio((s) => s.run);
  const mono = (
    <Toggle
      on={!!bus.mono}
      label="Mo"
      color="var(--accent-2)"
      title={track === null ? "Listen to the whole mix in mono" : `${name}: sum to mono (after the width)`}
      onChange={(on) => void run({ type: "set_channel_mono", track, mono: on })}
    />
  );
  if (track === null) return <div className="mx-stereo">{mono}</div>;
  return (
    <div className="mx-stereo">
      <Knob
        value={bus.trim_db ?? 0}
        min={-24}
        max={24}
        default={0}
        unit="db"
        size={18}
        bipolar
        ariaLabel={`${name} trim`}
        title="Input trim before the inserts (double-click resets)"
        format={dbText}
        onCommit={(trim_db) => void run({ type: "set_track_trim", track, trim_db })}
      />
      <Toggle on={!!bus.phase_invert} label="Ø" title={`${name}: flip the polarity (before the inserts)`} onChange={(invert) => void run({ type: "set_track_phase", track, invert })} />
      {mono}
      <Knob
        value={bus.width ?? 1}
        min={0}
        max={2}
        default={1}
        unit="generic"
        size={18}
        bipolar
        ariaLabel={`${name} width`}
        title="Stereo width after the inserts: 0 mono, 100% as is, 200% twice as wide (double-click resets)"
        format={pct}
        parse={(t) => {
          const v = parseFloat(t);
          return Number.isFinite(v) ? v / 100 : null;
        }}
        onCommit={(width) => void run({ type: "set_track_width", track, width })}
      />
    </div>
  );
}
