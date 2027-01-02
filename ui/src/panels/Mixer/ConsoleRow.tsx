import type { Id, Project, Track } from "../../api/types";
import { Knob, Toggle } from "../../components";
import { formatValue } from "../../components/scale";
import { useStudio } from "../../store";
import { formatWidth, linkLetter, parseWidth } from "./console";

export interface ConsoleRowProps {
  track: Track;
  project: Project;
  narrow: boolean;
}

/** The top of a track's strip: input trim, polarity, stereo width, link group and VCA. */
export function ConsoleRow({ track, project, narrow }: ConsoleRowProps) {
  const run = useStudio((s) => s.run);
  const b = track.bus;
  const id: Id = track.id;
  const vcas = project.vcas ?? [];
  return (
    <div className="mx-console" data-testid="mixer-console-row">
      <div className="mx-console-knobs">
        <Knob
          value={b.trim_db ?? 0}
          min={-24}
          max={24}
          default={0}
          unit="db"
          size={18}
          bipolar
          ariaLabel={`${track.name} input trim`}
          title={`Input trim: ${formatValue(b.trim_db ?? 0, "db")}, before the inserts (double-click: 0 dB)`}
          onCommit={(trim_db) => void run({ type: "set_track_trim", track: id, trim_db })}
        />
        <Toggle
          on={!!b.phase_invert}
          label="Ø"
          color="var(--accent-2)"
          title={b.phase_invert ? "Polarity flipped: click to restore" : "Flip the input polarity"}
          onChange={(invert) => void run({ type: "set_track_phase", track: id, invert })}
        />
        {!narrow && (
          <Knob
            value={b.width ?? 1}
            min={0}
            max={2}
            default={1}
            unit="generic"
            size={18}
            bipolar
            centre={1}
            format={formatWidth}
            parse={parseWidth}
            ariaLabel={`${track.name} stereo width`}
            title={`Stereo width: ${formatWidth(b.width ?? 1)}, after the inserts (0% mono, 100% as is, 200% wide)`}
            onCommit={(width) => void run({ type: "set_track_width", track: id, width })}
          />
        )}
      </div>
      <div className="mx-console-assign">
        <select
          className={`mx-mini${track.link != null ? " is-set" : ""}`}
          value={track.link ?? ""}
          title="Fader link group: faders, mutes and solos of a group move together"
          aria-label={`${track.name} link group`}
          onKeyDown={(e) => e.stopPropagation()}
          onChange={(e) => void run({ type: "set_track_link", track: id, link: e.target.value === "" ? null : Number(e.target.value) })}
        >
          <option value="">Link</option>
          {Array.from({ length: 8 }, (_, i) => (
            <option key={i} value={i}>
              {linkLetter(i)}
            </option>
          ))}
        </select>
        {vcas.length > 0 && (
          <select
            className={`mx-mini${track.vca != null ? " is-set" : ""}`}
            value={track.vca ?? ""}
            title="VCA: a VCA fader moves this track's level without moving its fader"
            aria-label={`${track.name} VCA`}
            onKeyDown={(e) => e.stopPropagation()}
            onChange={(e) => void run({ type: "set_track_vca", track: id, vca: e.target.value === "" ? null : Number(e.target.value) })}
          >
            <option value="">VCA</option>
            {vcas.map((v) => (
              <option key={v.id} value={v.id}>
                {v.name}
              </option>
            ))}
          </select>
        )}
      </div>
    </div>
  );
}
