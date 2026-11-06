import { useEffect, useMemo, useRef, useState } from "react";
import type { Clip, ParamInfo } from "../../../api/types";
import { ParamControl, Segmented, noteEventThrottled, onFrame } from "../../../components";
import { beatsPerBar } from "../../../lib/time";
import { currentBeat, useStudio } from "../../../store";
import type { FaceHint } from "./detect";
import { PAGE, accentStep, clearRow, drumLayout, newPatternStart, padRow, patternClip, playStep, stepCount, toggleStep, type Pad } from "./steps";
import type { FaceProps } from "./types";
import { acceptsSampleDrag, dropSample } from "../sampleDrop";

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
 * A drum machine's face: one row per sound, its knobs on the left and sixteen steps of the
 * track's pattern clip on the right. A step is a sixteenth note of the sound's note; clicking
 * writes or clears it (one command), Shift-click or A accents it. Arrow keys move between
 * steps, Space/Enter toggles. Without a pattern clip the grid offers to make one.
 */
export function DrumFace({ device, info, value, set, usual, pads: padNotes = {} }: FaceProps & { pads?: FaceHint["pads"] }) {
  const run = useStudio((s) => s.run);
  const select = useStudio((s) => s.select);
  const project = useStudio((s) => s.project);
  const selectedClip = useStudio((s) => s.selectedClip);
  const layout = useMemo(() => drumLayout(info.params, padNotes), [info.params, padNotes]);
  const track = project?.tracks.find((t) => t.instrument?.id === device.id) ?? null;
  const clip = project && track ? patternClip(project.clips, track.id, selectedClip) : null;
  const steps = clip ? stepCount(clip) : PAGE;
  const pages = Math.ceil(steps / PAGE);
  const [pageWanted, setPage] = useState(0);
  const page = Math.min(pageWanted, pages - 1);
  const playing = usePlayStep(clip);
  const [focus, setFocus] = useState<[number, number]>([0, 0]);
  const grid = useRef<HTMLDivElement>(null);
  const rows = layout.pads.filter((p) => p.note !== null);

  // Follow the playhead across pages while playing.
  useEffect(() => {
    if (playing >= 0) setPage(Math.floor(playing / PAGE));
  }, [playing]);

  const control = (p: ParamInfo) => (
    <ParamControl key={p.id} param={p} value={value(p)} size={24} usual={usual?.(p)} onCommit={(v) => set(p, v)} />
  );

  const newPattern = async () => {
    if (!project || !track) return;
    const bar = beatsPerBar(project.time_signature);
    const created = await run({ type: "add_midi_clip", track: track.id, start: newPatternStart(project.clips, track.id, bar), length: bar, name: "Pattern" });
    const id = created[0]?.[0];
    if (id !== undefined) select({ selectedTrack: track.id, selectedClip: id, selectedClips: [id] });
  };

  const hit = (pad: Pad, step: number, accent: boolean) => {
    if (!clip) return;
    const row = padRow(clip, pad, steps);
    if (accent && row[step] > 0) {
      const cmds = accentStep(clip, pad, step);
      if (cmds.length) void run(...cmds);
      return;
    }
    const cmd = toggleStep(clip, pad, step, accent);
    if (!cmd) return;
    void run(cmd);
    if (cmd.type === "add_notes") noteEventThrottled(`audition:${pad.note}`, 100, "audition", { device: device.id, kind: device.kind, pitch: pad.note });
  };

  const moveFocus = (r: number, s: number) => {
    const row = Math.max(0, Math.min(rows.length - 1, r));
    let step = s;
    let pg = page;
    if (step < 0) [step, pg] = page > 0 ? [PAGE - 1, page - 1] : [0, page];
    else if (step >= PAGE) [step, pg] = page < pages - 1 ? [0, page + 1] : [PAGE - 1, page];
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
          <span className="fx-drums-clip">{clip ? clip.name || "Pattern" : "No pattern clip"}</span>
          {pages > 1 && <Segmented value={page} options={Array.from({ length: pages }, (_, i) => String(i + 1))} label="Bar" onChange={setPage} />}
          {!clip && track && (
            <button type="button" className="rack-btn fx-drums-new" onClick={() => void newPattern()}>
              New pattern
            </button>
          )}
        </div>
        <div ref={grid} className="fx-drums-grid" role="grid" aria-label={`${info.name} steps${clip ? `, ${clip.name}` : ""}`} aria-rowcount={rows.length} aria-colcount={PAGE}>
          {layout.pads.map((pad) => {
            const r = rows.indexOf(pad);
            const row = clip && r >= 0 ? padRow(clip, pad, steps) : null;
            return (
              <div key={pad.name} className="fx-drums-row" role="row">
                <div
                  className="fx-drums-pad"
                  role="rowheader"
                  onDragOver={(e) => {
                    if (!/^Pad \d+$/.test(pad.name) || !acceptsSampleDrag(device, e.dataTransfer)) return;
                    e.preventDefault();
                    e.dataTransfer.dropEffect = "copy";
                    e.currentTarget.classList.add("drop-sample");
                  }}
                  onDragLeave={(e) => e.currentTarget.classList.remove("drop-sample")}
                  onDrop={(e) => {
                    e.currentTarget.classList.remove("drop-sample");
                    const n = /^Pad (\d+)$/.exec(pad.name);
                    if (!n || !acceptsSampleDrag(device, e.dataTransfer)) return;
                    e.preventDefault();
                    e.stopPropagation();
                    void dropSample(device, e.dataTransfer, Number(n[1]));
                  }}
                >
                  <button
                    type="button"
                    className="fx-drums-name"
                    title={row ? `Clear ${pad.name} on this bar` : pad.name}
                    disabled={!row}
                    onClick={() => {
                      const cmd = clip && clearRow(clip, pad, page);
                      if (cmd) void run(cmd);
                    }}
                  >
                    {pad.name}
                  </button>
                  <div className="fx-drums-knobs">{pad.params.map(control)}</div>
                </div>
                {!row && <span className="fx-drums-empty" role="gridcell" />}
                {row &&
                  Array.from({ length: PAGE }, (_, i) => {
                    const s = page * PAGE + i;
                    if (s >= steps) return <span key={i} className="fx-step is-out" role="gridcell" />;
                    const v = row[s];
                    const isFocus = focus[0] === r && focus[1] === i;
                    return (
                      <span key={i} role="gridcell">
                        <button
                          type="button"
                          data-cell={`${r}:${i}`}
                          className={`fx-step${v > 0 ? " is-on" : ""}${v >= 1 - 1e-3 ? " is-accent" : ""}${s === playing ? " is-play" : ""}${i % 4 === 0 ? " is-beat" : ""}`}
                          style={v > 0 ? { ["--vel" as string]: v } : undefined}
                          aria-pressed={v > 0}
                          aria-label={`${pad.name} step ${s + 1}${v >= 1 - 1e-3 ? ", accent" : ""}`}
                          tabIndex={isFocus ? 0 : -1}
                          onFocus={() => setFocus([r, i])}
                          onClick={(e) => hit(pad, s, e.shiftKey)}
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
