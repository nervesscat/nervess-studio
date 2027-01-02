// Device views: drawn editors (curves, graphs) shown above a device's controls in the rack,
// whether those are its face or the generic knob rows. A view is picked by the device's kind
// when a hint names one, else by what its params describe; a device no view suits shows
// only its controls.

import type { DeviceInfo } from "../api/types";
import { ArpView } from "./ArpView";
import { arpLayout } from "./arps";
import { CompressorView } from "./CompressorView";
import { DelayView } from "./DelayView";
import { DynamicsView } from "./DynamicsView";
import { delayLayout, reverbLayout } from "./echoes";
import { EqView } from "./EqView";
import { FilterView } from "./FilterView";
import { ReverbView } from "./ReverbView";
import { StepView } from "./StepView";
import { filterLayout } from "./filters";
import { compLayout, eqLayout, isDynamics } from "./layouts";
import type { DeviceView, DeviceViewProps } from "./types";
import { stepLayout } from "./steps";
import { WaveView } from "./WaveView";
import { waveLayout } from "./wavetables";
import "./devices.css";

export type { DeviceView, DeviceViewProps } from "./types";

const isEffect = (info: DeviceInfo) => info.role === "effect";
const isInstrument = (info: DeviceInfo) => info.role === "instrument";

/** In order: the first that matches draws. */
export const VIEWS: DeviceView[] = [
  { name: "eq", matches: (i) => isEffect(i) && eqLayout(i.params) !== null, component: EqView },
  { name: "compressor", matches: (i) => isEffect(i) && compLayout(i.params) !== null, component: CompressorView },
  // A gated reverb's Threshold opens its tail; it turns nothing down.
  { name: "dynamics", matches: (i) => isEffect(i) && isDynamics(i.params) && reverbLayout(i.params) === null, component: DynamicsView },
  { name: "filter", matches: (i) => isEffect(i) && filterLayout(i.params) !== null, component: FilterView },
  { name: "delay", matches: (i) => isEffect(i) && delayLayout(i.params) !== null, component: DelayView },
  { name: "reverb", matches: (i) => isEffect(i) && reverbLayout(i.params) !== null, component: ReverbView },
  { name: "steps", matches: (i) => isEffect(i) && stepLayout(i.params) !== null, component: StepView },
  { name: "arp", matches: (i) => isInstrument(i) && arpLayout(i.params) !== null, component: ArpView },
  { name: "wavetable", matches: (i) => isInstrument(i) && waveLayout(i.params) !== null, component: WaveView },
];

/** Kinds that take a named view, or none, whatever their params suggest. */
export const VIEW_HINTS: Record<string, string> = {};

export function viewFor(info: DeviceInfo, views: readonly DeviceView[] = VIEWS, hints: Record<string, string> = VIEW_HINTS): DeviceView | null {
  const hint = hints[info.kind];
  if (hint === "none") return null;
  if (hint) return views.find((v) => v.name === hint) ?? null;
  return views.find((v) => v.matches(info)) ?? null;
}

/**
 * Every view that suits the device, in registry order (a channel strip gets its EQ curve and
 * its dynamics curve); a hint picks exactly one, or none.
 */
export function viewsFor(info: DeviceInfo, views: readonly DeviceView[] = VIEWS, hints: Record<string, string> = VIEW_HINTS): DeviceView[] {
  const hint = hints[info.kind];
  if (hint) {
    const one = viewFor(info, views, hints);
    return one ? [one] : [];
  }
  return views.filter((v) => v.matches(info));
}

/** The device's views side by side, or nothing. */
export function DeviceViewStrip(props: DeviceViewProps) {
  const views = viewsFor(props.info);
  if (!views.length) return null;
  return (
    <div className={`dv-strip ${views.map((v) => `dv-${v.name}-strip`).join(" ")}`}>
      {views.map(({ name, component: View }) => (
        <View key={name} {...props} />
      ))}
    </div>
  );
}
