import type { ReactNode } from "react";
import type { ParamControlProps } from "../../../components";
import type { Device, DeviceInfo, ParamInfo } from "../../../api/types";

/** What every editor face gets: the device, its description and how to edit it. */
export interface FaceProps {
  device: Device;
  info: DeviceInfo;
  /** A param's current value (its default when unset). */
  value: (p: ParamInfo) => number;
  /** One param, one command. */
  set: (p: ParamInfo, value: number) => void;
  /** Several params as one `set_params` (one undo step). */
  setMany: (values: Record<string, number>) => void;
  /** Where the human usually leaves a param, when the taste profile knows. */
  usual?: (p: ParamInfo) => number | undefined;
  /**
   * The rack's control for a knob param (live automation, write mode). Faces that show knobs use
   * it when given, a plain `ParamControl` otherwise; a face with its own widgets passes `draw`.
   */
  control?: (p: ParamInfo, size?: number, draw?: (props: ParamControlProps) => ReactNode) => ReactNode;
}
