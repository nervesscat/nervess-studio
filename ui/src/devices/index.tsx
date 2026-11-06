// Device views: drawn editors (curves, graphs) shown above a device's controls in the rack,
// whether those are its face or the generic knob rows. A view is picked by the device's kind
// when a hint names one, else by what its params describe; a device no view suits shows
// only its controls.

import type { DeviceInfo } from "../api/types";
import { CompressorView } from "./CompressorView";
import { EqView } from "./EqView";
import { FilterView } from "./FilterView";
import { compLayout, eqLayout, filterLayout } from "./layouts";
import type { DeviceView, DeviceViewProps } from "./types";
import "./devices.css";

export type { DeviceView, DeviceViewProps } from "./types";

const isEffect = (info: DeviceInfo) => info.role === "effect";

/** In order: the first that matches draws. */
export const VIEWS: DeviceView[] = [
  { name: "eq", matches: (i) => isEffect(i) && eqLayout(i.params) !== null, component: EqView },
  { name: "compressor", matches: (i) => isEffect(i) && compLayout(i.params) !== null, component: CompressorView },
  { name: "filter", matches: (i) => isEffect(i) && filterLayout(i.params) !== null, component: FilterView },
];

/** Kinds that take a named view, or none, whatever their params suggest. */
export const VIEW_HINTS: Record<string, string> = {};

export function viewFor(info: DeviceInfo, views: readonly DeviceView[] = VIEWS, hints: Record<string, string> = VIEW_HINTS): DeviceView | null {
  const hint = hints[info.kind];
  if (hint === "none") return null;
  if (hint) return views.find((v) => v.name === hint) ?? null;
  return views.find((v) => v.matches(info)) ?? null;
}

/** The device's view, or nothing. */
export function DeviceViewStrip(props: DeviceViewProps) {
  const view = viewFor(props.info);
  if (!view) return null;
  const View = view.component;
  return (
    <div className={`dv-strip dv-${view.name}-strip`}>
      <View {...props} />
    </div>
  );
}
