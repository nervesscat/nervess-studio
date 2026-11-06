import { FmFace } from "./FmFace";
import { PanelFace } from "./PanelFace";
import { faceFor } from "./detect";
import type { FaceProps } from "./types";
import "./faces.css";

export { faceFor } from "./detect";
export type { FaceProps } from "./types";

/** The device's editor face, or `null` when it has none (the rack shows knob rows then). */
export function DeviceFace(props: FaceProps) {
  const f = faceFor(props.info);
  if (!f) return null;
  return f.face === "fm" ? <FmFace {...props} /> : <PanelFace {...props} theme={f.theme} />;
}
