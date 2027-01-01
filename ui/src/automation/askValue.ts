import type { Beats } from "../api/types";
import { formatPositionIn, meterRuns } from "../lib/meter";
import { askText } from "../overlays/questions";
import { useStudio } from "../store";
import type { LaneTarget } from "./model";

/** Asks for the exact value of an automation point, as its readout shows it ("-6.0 dB"); null when cancelled. */
export async function askPointValue(t: Pick<LaneTarget, "label" | "format" | "parse">, value: number, beat: Beats): Promise<number | null> {
  const project = useStudio.getState().project;
  const place = project ? ` at ${formatPositionIn(meterRuns(project.time_signature, project.meter_changes), beat).replace(/:000$/, "")}` : "";
  let typed: number | null = null;
  await askText(`${t.label}${place}`, t.format(value), "Set", undefined, (text) => {
    typed = t.parse(text, value);
    if (typed === null) throw new Error(`Type a value like ${t.format(value)}`);
  });
  return typed;
}
