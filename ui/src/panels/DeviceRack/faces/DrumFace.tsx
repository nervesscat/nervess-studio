import { useEffect, useMemo, useRef, useState } from "react";
import type { Clip, Command, ParamInfo } from "../../../api/types";
import { ParamControl, Segmented, Select, noteEventThrottled, onFrame } from "../../../components";
import { barAt, barLength, meterAt, meterRuns } from "../../../lib/meter";
import { sigBeat } from "../../../lib/time";
import { whenSettled } from "../../../lib/settled";
import { currentBeat, useStudio } from "../../../store";
import type { FaceHint } from "./detect";
import { PlayPad, usePadPlay } from "./PlayPad";
import { ACCENT, STEP, VELOCITY, accentStep, clearRow, drumLayout, newPattern as nextPattern, padRow, pageSteps, paintSteps, patternClip, playStep, stepCount, toggleStep, type Pad } from "./steps";
import type { FaceProps } from "./types";
import { useStepPaint, type StepStroke } from "./useStepPaint";

/** Up to this many bars have a button each. */
const MAX_TABS = 16;

/** What a step under a stroke shows: what is there already, where it draws over a hit. */
const strokeValue = (s: StepStroke, was: number) => (!s.on ? 0 : was > 0 ? was : s.accent ? ACCENT : VELOCITY);

/** The playhead's step in `clip`, updated only when it moves to another step. */
function usePlayStep(clip: Clip | null): number {
  const playing = useStudio((s) => s.transport.playing);
  const [step, setStep] = useState(-1);
  const last = useRef(-1);
  useEffect(() => {
    const show = (s: number) => {
      if (s !== last.current) setStep((last.current = s));
    };
    if (!clip || !playing) return show(-1);
    return onFrame(() => show(playStep(clip, currentBeat())));
  }, [clip, playing]);
  return step;
}

/**
 * A drum machine's face: one row per sound, its knobs on the left and a bar of the
 * track's pattern clip on the right. A step is a sixteenth note of the sound's note; clicking
 * writes or clears it (one command), a drag along the row draws or wipes several (one command
 * too), Shift-click or A accents it. Arrow keys move between
 * steps, Space/Enter toggles. A sound's name plays it, the ✕ beside it clears its row. Without a pattern clip the first step makes one.
 */
export function DrumFace({ device, info, value, set, usual, control: rackControl, pads: padNotes = {} }: FaceProps & { pads?: FaceHint["pads"] }) {
  const run = useStudio((s) => s.run);
  const select = useStudio((s) => s.select);
  const project = useStudio((s) => s.project);
  const selectedClip = useStudio((s) => s.selectedClip);
  const layout = useMemo(() => drumLayout(info.params, padNotes), [info.params, padNotes]);
  const track = project?.tracks.find((t) => t.instrument?.id === device.id) ?? null;
  const clip = project && track ? patternClip(project.clips, track.id, selectedClip) : null;
  // With several clips on the track, which one is open: its bar on the ruler.
  const several = !!clip && !!project && project.clips.filter((c) => c.track === clip.track && c.content.type === "midi").length > 1;
  const runs = useMemo(() => meterRuns(project?.time_signature ?? [4, 4], project?.meter_changes), [project?.time_signature, project?.meter_changes]);
  const place = several ? barAt(runs, clip.start).bar : null;
  // No pattern yet: the steps are there all the same, and the first one clicked makes it.
  const draft: Clip | null =
    clip || !project || !track || project.next_id === undefined
      ? null
      : { id: project.next_id, track: track.id, name: "Pattern", ...nextPattern(project.clips, track.id, runs), content: { type: "midi", notes: [] } };
  const shown = clip ?? draft;
  // A page is a bar of the meter the clip stands in; its beats are shaded.
  const at = shown?.start ?? 0;
  const PAGE = pageSteps(barLength(runs, at));
  const beat = Math.max(1, Math.round(sigBeat(meterAt(runs, at)) / STEP));
  const steps = shown ? stepCount(shown) : PAGE;
  const pages = Math.ceil(steps / PAGE);
  const [pageWanted, setPage] = useState(0);
  const page = Math.min(pageWanted, pages - 1);
  const playing = usePlayStep(clip);
  const play = usePadPlay(track?.id);
  const [focus, setFocus] = useState<[number, number]>([0, 0]);
  const grid = useRef<HTMLDivElement>(null);
  const rows = layout.pads.filter((p) => p.note !== null);

  // Follow the playhead across pages while playing.
  useEffect(() => {
    if (playing >= 0) setPage(Math.floor(playing / PAGE));
  }, [playing, PAGE]);

  const control = (p: ParamInfo) => rackControl?.(p, 24) ?? (
    <ParamControl key={p.id} param={p} value={value(p)} size={24} usual={usual?.(p)} onCommit={(v) => set(p, v)} />
  );

  /**
   * Writes what `build` makes of the clip. Without one, a new pattern and its first steps are one
   * edit; a step clicked while it is on its way waits for it.
   */
  const write = (build: (c: Clip) => Command[]): Promise<unknown> | void => {
    if (clip) {
      const cmds = build(clip);
      return cmds.length ? run(...cmds) : undefined;
    }
    if (!draft) return;
    const cmds = build(draft);
    if (!cmds.length) return;
    return run({ type: "add_midi_clip", track: draft.track, start: draft.start, length: draft.length, name: draft.name }, ...cmds).then((created) => {
      const id = created[0]?.[0];
      if (id !== undefined) select({ selectedTrack: draft.track, selectedClip: id, selectedClips: [id] });
    });
  };
  const latest = useRef(write);
  latest.current = write;
  const edit = (build: (c: Clip) => Command[]) =>
    clip ? write(build) : new Promise<unknown>((done) => whenSettled(() => void Promise.resolve(latest.current(build)).finally(() => done(undefined))));

  const hit = (pad: Pad, step: number, accent: boolean) => {
    if (!shown) return;
    const was = padRow(shown, pad, steps)[step] > 0;
    if (accent && was) return void edit((c) => accentStep(c, pad, step));
    const ran = edit((c) => {
      const cmd = toggleStep(c, pad, step, accent);
      return cmd ? [cmd] : [];
    });
    if (!was)
      noteEventThrottled(`audition:${pad.note}`, 100, "audition", {
        device: device.id,
        kind: device.kind,
        pitch: pad.note,
        velocity: accent ? ACCENT : VELOCITY,
      });
    return ran;
  };

  const paint = useStepPaint((s) => {
    const pad = rows[s.row];
    if (!shown || !pad) return;
    if (s.steps.length === 1) return hit(pad, s.steps[0], s.accent);
    return edit((c) => {
      const cmd = paintSteps(c, pad, s.steps, s.on, s.accent);
      return cmd ? [cmd] : [];
    });
  });

  const knobs = Math.max(1, ...layout.pads.map((pad) => pad.params.length));

  const moveFocus = (r: number, s: number) => {
    const row = Math.max(0, Math.min(rows.length - 1, r));
    let step = s;
    let pg = page;
    if (step < 0) [step, pg] = page > 0 ? [PAGE - 1, page - 1] : [0, page];
    else if (step >= PAGE) [step, pg] = page < pages - 1 ? [0, page + 1] : [PAGE - 1, page];
    step = Math.min(step, steps - pg * PAGE - 1); // a clip may end inside its last bar
    setFocus([row, step]);
    const target = () => grid.current?.querySelector<HTMLElement>(`[data-cell="${row}:${step}"]`)?.focus();
    // Same page: the button is there now; another page renders first.
    if (pg === page) target();
    else {
      setPage(pg);
      requestAnimationFrame(target);
    }
  };

  return (
    <div className="fx-face fx-drums">
      {layout.globals.length > 0 && <div className="fx-drums-globals">{layout.globals.map(control)}</div>}
      <div className="fx-drums-main">
        <div className="fx-drums-bar">
          {clip ? <span className="fx-drums-clip">{clip.name || "Pattern"}</span> : <span>No pattern yet: click a step to start one</span>}
          {place !== null && <span>at bar {place}</span>}
          {/* More bars than fit beside each other: a list, so the steps stay where they are. */}
          {pages > MAX_TABS && (
            <label className="fx-drums-page">
              Bar
              <Select value={page} options={Array.from({ length: pages }, (_, i) => ({ value: i, label: `${i + 1} of ${pages}` }))} title="The bar of the clip shown" onChange={setPage} />
            </label>
          )}
          {pages > 1 && pages <= MAX_TABS && <Segmented value={page} options={Array.from({ length: pages }, (_, i) => String(i + 1))} label="Bar" onChange={setPage} />}
        </div>
        <div ref={grid} className="fx-drums-grid" style={{ ["--steps" as string]: PAGE, ["--knobs" as string]: knobs }} role="grid" aria-label={`${info.name} steps${clip ? `, ${clip.name}` : ""}`} aria-rowcount={rows.length} aria-colcount={PAGE}>
          {layout.pads.map((pad) => {
            const r = rows.indexOf(pad);
            const row = shown && r >= 0 ? padRow(shown, pad, steps) : null;
            return (
              <div key={pad.name} className="fx-drums-row" role="row">
                <div className="fx-drums-pad" role="rowheader" style={{ gridColumn: `1 / span ${knobs + 1}` }}>
                  <div className="fx-drums-head">
                    {pad.note === null || !track ? (
                      <span className="fx-drums-name">{pad.name}</span>
                    ) : (
                      <PlayPad className="fx-drums-name" title={`Play ${pad.name}`} note={pad.note} play={play}>
                        {pad.name}
                      </PlayPad>
                    )}
                    {clip && row && clearRow(clip, pad, page, PAGE) && (
                      <button
                        type="button"
                        className="fx-pad-clear"
                        title={`Clear ${pad.name} on this bar`}
                        onClick={() => {
                          const cmd = clearRow(clip, pad, page, PAGE);
                          if (cmd) void run(cmd);
                        }}
                      >
                        ✕
                      </button>
                    )}
                  </div>
                  {/* What the first row names in the same place is not named again under it. */}
                  <div className="fx-drums-knobs">
                    {pad.params.map((p, i) => (
                      <span key={p.id} className={pad !== layout.pads[0] && layout.pads[0].params[i]?.name === p.name ? "fx-drums-knob is-named" : "fx-drums-knob"}>
                        {control(p)}
                      </span>
                    ))}
                  </div>
                </div>
                {!row && <span style={{ gridColumn: `${knobs + 2} / -1` }} role="gridcell" />}
                {row &&
                  Array.from({ length: PAGE }, (_, i) => {
                    const s = page * PAGE + i;
                    if (s >= steps) return <span key={i} className="fx-step is-out" role="gridcell" />;
                    const v = paint.stroke?.row === r && paint.stroke.steps.includes(s) ? strokeValue(paint.stroke, row[s]) : row[s];
                    const isFocus = focus[0] === r && focus[1] === i;
                    return (
                      <span key={i} role="gridcell">
                        <button
                          type="button"
                          data-cell={`${r}:${i}`}
                          className={`fx-step${v > 0 ? " is-on" : ""}${v >= 1 - 1e-3 ? " is-accent" : ""}${s === playing ? " is-play" : ""}${i % beat === 0 ? " is-beat" : ""}`}
                          style={v > 0 ? { ["--vel" as string]: v } : undefined}
                          aria-pressed={v > 0}
                          aria-label={`${pad.name} step ${s + 1}${v >= 1 - 1e-3 ? ", accent" : ""}`}
                          tabIndex={isFocus ? 0 : -1}
                          onFocus={() => setFocus([r, i])}
                          onPointerDown={(e) => {
                            if (e.button !== 0) return;
                            // Touch holds the pointer on the first step; let the drag reach the others.
                            e.currentTarget.releasePointerCapture?.(e.pointerId);
                            if (e.shiftKey && row[s] > 0) void hit(pad, s, true);
                            else paint.start(r, s, row[s] === 0, e.shiftKey);
                          }}
                          onPointerEnter={() => paint.over(r, s)}
                          // A press without a pointer: a screen reader's.
                          onClick={(e) => e.detail === 0 && void hit(pad, s, e.shiftKey)}
                          onKeyDown={(e) => {
                            const d = { ArrowLeft: [0, -1], ArrowRight: [0, 1], ArrowUp: [-1, 0], ArrowDown: [1, 0] }[e.key];
                            if (d) {
                              e.preventDefault();
                              e.stopPropagation();
                              moveFocus(r + d[0], i + d[1]);
                            } else if (e.key === " " || e.key === "Enter") {
                              // Handled here so the global Space (play) never sees it.
                              e.preventDefault();
                              e.stopPropagation();
                              if (!e.repeat) hit(pad, s, e.shiftKey);
                            } else if (e.key === "a" || e.key === "A") {
                              e.preventDefault();
                              e.stopPropagation();
                              hit(pad, s, true);
                            }
                          }}
                        />
                      </span>
                    );
                  })}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
