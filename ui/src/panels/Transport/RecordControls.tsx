import { api } from "../../api/client";
import type { RecordMode, RecordSettings } from "../../api/types";
import { NumberDrag, Select } from "../../components";
import { QUANTIZE_GRIDS, quantizeIndex } from "../../lib/io";
import { formatCombo } from "../../shortcuts";
import { useStudio } from "../../store";
import { Icon } from "../../components/Icon";
import { toast } from "../../overlays/toasts";

const st = useStudio.getState;
const settings = (patch: Partial<RecordSettings>) => void st().ioCall(() => api.io.settings(patch));

const MODES: { value: RecordMode; label: string }[] = [
  { value: "overdub", label: "Overdub" },
  { value: "replace", label: "Replace" },
  { value: "takes", label: "Takes" },
];
const GRIDS = QUANTIZE_GRIDS.map((g, i) => ({ value: i, label: g.label }));

/** The record button; disabled (with a reason) when the studio has no live input. */
export function RecordButton() {
  const available = useStudio((s) => s.ioAvailable === true);
  const state = useStudio((s) => s.io?.state ?? "idle");
  const countingIn = useStudio((s) => s.transport.counting_in === true);
  const armed = useStudio((s) => s.project?.tracks.filter((t) => t.armed).length ?? 0);
  const keys = formatCombo("Shift+R");
  const phase = state === "recording" ? "recording" : state === "count_in" || countingIn ? "count" : "idle";
  const title = !available
    ? "Recording needs a studio with live input (this one has none)"
    : phase === "recording"
      ? `Recording: click to stop and keep it (${keys})`
      : phase === "count"
        ? `Counting in: click to cancel (${keys})`
        : armed === 0
          ? `Record (${keys}): arm a track first (● on its header)`
          : `Record on ${armed} armed track${armed > 1 ? "s" : ""} (${keys})`;
  return (
    <button
      className={`tp-btn tp-rec${phase === "recording" ? " on" : ""}${phase === "count" ? " is-count" : ""}`}
      data-testid="record"
      aria-label="Record"
      aria-pressed={phase !== "idle"}
      title={title}
      disabled={!available}
      onClick={() => void st().toggleRecord()}
    >
      <Icon name="record" size={12} />
    </button>
  );
}

/** What the capture button says: how many notes wait, or why there is nothing. */
export function captureTitle(notes: number, recording: boolean, keys: string): string {
  if (recording) return "Capture MIDI: not while recording";
  if (notes === 0) return "Capture MIDI: play something first (notes played while not recording are kept)";
  return `Capture MIDI: turn the last phrase you played (${notes} note${notes === 1 ? "" : "s"}) into a clip (${keys})`;
}

/** Lands the last phrase played while not recording as a clip. */
export async function captureMidi() {
  try {
    const r = await api.io.capture();
    st().setIo(r.status);
    toast(`Captured ${r.notes} note${r.notes === 1 ? "" : "s"}`);
  } catch (e) {
    toast(e instanceof Error ? e.message : String(e), "error");
  }
}

/** The capture button, with the number of notes waiting; shown only with live input. */
export function CaptureButton() {
  const available = useStudio((s) => s.ioAvailable === true);
  const notes = useStudio((s) => s.io?.capture_notes ?? 0);
  const recording = useStudio((s) => (s.io?.state ?? "idle") !== "idle");
  if (!available) return null;
  return (
    <button
      className={`tp-btn tp-small${notes > 0 && !recording ? " on" : ""}`}
      title={captureTitle(notes, recording, formatCombo("Shift+Alt+R"))}
      aria-label="Capture MIDI"
      data-testid="capture-midi"
      disabled={notes === 0 || recording}
      onClick={() => void captureMidi()}
    >
      CAP
      {notes > 0 && <sup className="tp-count">{notes > 99 ? "99+" : notes}</sup>}
    </button>
  );
}

/** Record mode, quantise-on-record and punch in/out; shown only with live input. */
export function RecordOptions() {
  const s = useStudio((x) => x.io?.settings);
  const loop = useStudio((x) => x.project?.loop_region ?? null);
  const busy = useStudio((x) => x.io?.state !== "idle");
  if (!s) return null;
  const q = s.quantize;
  const punch = s.punch;
  return (
    <>
      <Select<RecordMode> value={s.mode} options={MODES} width={74} title="Record mode: overdub adds to what is there, replace clears it first, takes keeps every pass as a take to pick or comp" onChange={(mode) => settings({ mode })} />
      <Select<number>
        value={quantizeIndex(q?.grid)}
        options={GRIDS}
        width={62}
        title="Quantise recorded notes to this grid"
        onChange={(i) => {
          const grid = QUANTIZE_GRIDS[i].grid;
          settings({ quantize: grid ? { grid, strength: q?.strength ?? 1, ends: q?.ends ?? false } : null });
        }}
      />
      {q && (
        <>
          <NumberDrag
            value={Math.round(q.strength * 100)}
            min={0}
            max={100}
            step={1}
            width={34}
            title="Quantise strength (%)"
            format={(v) => `${v}%`}
            parse={(t) => parseFloat(t)}
            onCommit={(v) => settings({ quantize: { ...q, strength: v / 100 } })}
          />
          <button
            className={`tp-btn tp-small${q.ends ? " on" : ""}`}
            title="Quantise note ends too"
            aria-pressed={q.ends}
            onClick={() => settings({ quantize: { ...q, ends: !q.ends } })}
          >
            END
          </button>
        </>
      )}
      <button
        className={`tp-btn tp-small${punch ? " on" : ""}`}
        title={
          punch
            ? `Punch in/out: beats ${fmt(punch[0])}–${fmt(punch[1])}. Click to clear.`
            : loop
              ? `Punch in/out over the loop region (beats ${fmt(loop[0])}–${fmt(loop[1])})`
              : "Punch in/out: set a loop region first, it becomes the punch region"
        }
        aria-pressed={!!punch}
        disabled={busy || (!punch && !loop)}
        onClick={() => settings({ punch: punch ? null : loop })}
      >
        PUNCH
      </button>
      <button
        className={`tp-btn tp-small${s.loop_merge ? " on" : ""}`}
        title={s.loop_merge ? "Cycle merge: MIDI loop passes add up into one (click to keep each pass as a take)" : "Cycle merge off: each MIDI loop pass is a take (click to add the passes up into one)"}
        aria-pressed={!!s.loop_merge}
        onClick={() => settings({ loop_merge: !s.loop_merge })}
      >
        MERGE
      </button>
    </>
  );
}

const fmt = (b: number) => (Number.isInteger(b) ? String(b) : b.toFixed(2));
