import { useEffect, useRef, useState } from "react";
import { api } from "../../api/client";
import type { AudioInfo } from "../../api/types";
import { publishAudio, subscribeAudio } from "../../api/audioPoll";
import { useStudio } from "../../store";
import { cpuBand, describeAudio, formatCpu, smoothLoad } from "./cpu";

/** The transport's DSP load gauge: render time against the audio deadline, plus dropouts. */
export function CpuMeter() {
  const [info, setInfo] = useState<AudioInfo | null>(null);
  const [load, setLoad] = useState(0);
  const [reopening, setReopening] = useState(false);
  const lastXruns = useRef<number | null>(null);
  const [newXruns, setNewXruns] = useState(0);

  const take = (a: AudioInfo) => {
    setInfo(a);
    setLoad((prev) => smoothLoad(prev, a.cpu_load));
    // Dropouts since the gauge last looked: flash them until a quiet second passes.
    const before = lastXruns.current;
    lastXruns.current = a.xruns;
    setNewXruns(before === null || a.xruns < before ? 0 : a.xruns - before);
  };

  // The shared poll (the status bar reads the same answers).
  const takeRef = useRef(take);
  takeRef.current = take;
  // Every answer, unchanged ones too: the smoothing and the dropout flash move on each poll.
  useEffect(() => subscribeAudio((a) => (a ? takeRef.current(a) : setInfo(null)), undefined, true), []);

  const reopen = () => {
    if (reopening) return;
    setReopening(true);
    lastXruns.current = null;
    api
      .reopenAudio()
      .then(publishAudio)
      .catch(() => setInfo(null))
      .finally(() => setReopening(false));
  };

  const band = info ? cpuBand(load) : "hot";
  const pct = Math.max(0, Math.min(1, load)) * 100;
  return (
    <button
      className={`tp-cpu tp-cpu-${band}${info?.stalled ? " stalled" : ""}${newXruns > 0 ? " xrun" : ""}`}
      title={describeAudio(info, load)}
      aria-label={`DSP load ${formatCpu(load)}`}
      disabled={reopening}
      onClick={reopen}
      onContextMenu={(e) => {
        e.preventDefault();
        useStudio.getState().setDialog("audio");
      }}
    >
      <span className="tp-unit">CPU</span>
      <span className="tp-cpu-bar">
        <span className="tp-cpu-fill" style={{ transform: `scaleX(${pct / 100})` }} />
      </span>
      <span className="tp-cpu-val">{info ? formatCpu(load) : "—"}</span>
      {info && info.xruns > 0 && <span className="tp-cpu-xruns">{info.xruns}</span>}
    </button>
  );
}
