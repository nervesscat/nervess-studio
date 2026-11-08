import { DrumFace } from "./DrumFace";
import { FmFace } from "./FmFace";
import { PadsFace } from "./PadsFace";
import { PanelFace } from "./PanelFace";
import { ZonesFace } from "./ZonesFace";
import { faceFor } from "./detect";
import type { FaceProps } from "./types";
import "./faces.css";

export { faceFor } from "./detect";
export type { FaceProps } from "./types";

/** The device's editor face, or `null` when it has none (the rack shows knob rows then). */
export function DeviceFace(props: FaceProps) {
  const f = faceFor(props.info);
  if (!f) return null;
  if (f.face === "fm") return <FmFace {...props} />;
  if (f.face === "zones") return <ZonesFace {...props} />;
  if (f.face === "pads") return <PadsFace {...props} pads={f.pads} sequencer={f.sequencer} />;
  if (f.face === "drums") return <DrumFace {...props} pads={f.pads} />;
  return <PanelFace {...props} theme={f.theme} />;
}
