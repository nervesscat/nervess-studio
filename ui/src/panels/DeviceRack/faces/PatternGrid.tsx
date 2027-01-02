import { useState } from "react";
import type { ParamInfo } from "../../../api/types";
import { NumberDrag, Segmented } from "../../../components";
import { useStudio } from "../../../store";
import { pitchName } from "../../PianoRoll/geometry";
import type { FaceHint } from "./detect";
import { MAX_STEPS, padSteps, patternLength, setLength, setStep, stepValue, toggled } from "./drumPattern";
import { dataCommand, padSource, type SamplerPad } from "./pads";
import { PlayPad, usePadPlay } from "./PlayPad";
import type { FaceProps } from "./types";
import { useStepGrid } from "./useStepGrid";
import { useStepPaint } from "./useStepPaint";

const PAGE = 16;

/**
 * The device's own sequencer patterns: one row per pad, a page of sixteen steps at a time.
 * Clicking a step writes or clears a hit (Shift: an accent) in the shown pattern's data entry,
 * one command a click, a drag along the row draws or wipes several in one command; the pattern buttons switch which pattern plays (its param).
 */
export function PatternGrid({ device, info, value, set, pads, sequencer }: Pick<FaceProps, "device" | "info" | "value" | "set"> & { pads: SamplerPad[]; sequencer: NonNullable<FaceHint["sequencer"]> }) {
  const run = useStudio((s) => s.run);
  const play = usePadPlay(useStudio((s) => s.project?.tracks.find((t) => t.instrument?.id === device.id)?.id));
  const param: ParamInfo | undefined = info.params.find((p) => p.id === sequencer.param && p.unit === "choice");
  const names = param?.choices ?? ["A"];
  const playing = param ? Math.round(value(param)) : 0;
  const [shownWanted, setShown] = useState<number | null>(null);
  const shown = Math.min(shownWanted ?? playing, names.length - 1);
  const key = `${sequencer.data}${names[shown]}`;
  const text = device.data?.[key] ?? "";
  const length = patternLength(text);
  const pages = Math.ceil(length / PAGE);
  const [pageWanted, setPage] = useState(0);
  const page = Math.min(pageWanted, pages - 1);
  const data = device.data ?? {};

  const write = (next: string) => (next !== text ? run(dataCommand(device.id, key, next)) : undefined);

  const { grid, focus, setFocus, onKey } = useStepGrid({ rows: pads.length, steps: length, size: PAGE, page, pages, setPage });
  const paint = useStepPaint((s) => {
    const pad = pads[s.row];
    const steps = padSteps(text, pad.n);
    if (s.steps.length === 1) return write(setStep(text, pad.n, s.steps[0], toggled(steps[s.steps[0]], s.accent), length));
    const changed = s.steps.filter((i) => stepValue(steps[i]) > 0 !== s.on);
    return write(changed.reduce((out, i) => setStep(out, pad.n, i, s.on ? (s.accent ? "X" : "x") : ".", length), text));
  });

  return (
    <div className="fx-pattern">
      <div className="fx-drums-bar">
        <Segmented
          value={shown}
          options={names}
          label="Pattern"
          onChange={(i) => {
            setShown(i);
            if (param && i !== playing) set(param, i);
          }}
        />
        <label className="fx-zone-field fx-pattern-len">
          <span>Steps</span>
          <NumberDrag value={length} min={1} max={MAX_STEPS} step={1} width={36} title="Pattern length in steps" onCommit={(n) => write(setLength(text, n))} />
        </label>
        {pages > 1 && <Segmented value={page} options={Array.from({ length: pages }, (_, i) => String(i + 1))} label="Page" onChange={setPage} />}
      </div>
      <div ref={grid} className="fx-drums-grid fx-pattern-grid" role="grid" aria-label={`${info.name} pattern ${names[shown]}`}>
        {pads.map((p, r) => {
          const steps = padSteps(text, p.n);
          const label = padSource(p, data, p.sound ? value(p.sound) : undefined).label;
          return (
            <div key={p.n} className="fx-drums-row" role="row">
              <div className="fx-drums-pad" role="rowheader">
                <PlayPad className="fx-pattern-pad" title={`${p.group}: ${label}. Press to play.`} note={p.note} play={play}>
                  <span className="fx-pad-num">{p.n}</span> {label}
                </PlayPad>
                <span className="fx-pad-note">{pitchName(p.note)}</span>
              </div>
              {Array.from({ length: PAGE }, (_, i) => {
                const s = page * PAGE + i;
                if (s >= length) return <span key={i} className="fx-step is-out" role="gridcell" />;
                const was = stepValue(steps[s]);
                const stroke = paint.stroke?.row === r && paint.stroke.steps.includes(s) ? paint.stroke : null;
                const v = !stroke ? was : !stroke.on ? 0 : was > 0 ? was : stroke.accent ? 2 : 1;
                return (
                  <span key={i} role="gridcell">
                    <button
                      type="button"
                      data-cell={`${r}:${i}`}
                      className={`fx-step${v > 0 ? " is-on" : ""}${v >= 2 ? " is-accent" : ""}${i % 4 === 0 ? " is-beat" : ""}`}
                      style={v > 0 ? { ["--vel" as string]: Math.min(1, v) } : undefined}
                      aria-pressed={v > 0}
                      aria-label={`${p.group} step ${s + 1}${v >= 2 ? ", accent" : ""}`}
                      title={steps[s] && v > 0 && v < 1 ? `${Math.round(v * 100)} % chance` : undefined}
                      tabIndex={focus[0] === r && focus[1] === i ? 0 : -1}
                      onFocus={() => setFocus([r, i])}
                      onPointerDown={(e) => {
                        if (e.button !== 0) return;
                        e.currentTarget.releasePointerCapture?.(e.pointerId);
                        // Shift on a hit makes it an accent: nothing to draw further.
                        if (e.shiftKey && was > 0) void write(setStep(text, p.n, s, toggled(steps[s], true), length));
                        else paint.start(r, s, was === 0, e.shiftKey);
                      }}
                      onPointerEnter={() => paint.over(r, s)}
                      onKeyDown={(e) => onKey(e, r, i, was > 0, (accent) => void write(setStep(text, p.n, s, toggled(steps[s], accent), length)))}
                      // A press without a pointer: a screen reader's.
                      onClick={(e) => e.detail === 0 && void write(setStep(text, p.n, s, toggled(steps[s], e.shiftKey), length))}
                    />
                  </span>
                );
              })}
            </div>
          );
        })}
      </div>
    </div>
  );
}
