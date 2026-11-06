import type { ComponentType } from "react";
import type { Device, DeviceInfo, ParamInfo } from "../api/types";

/** What every device view gets: the device, its description and how to edit it. */
export interface DeviceViewProps {
  device: Device;
  info: DeviceInfo;
  /** A param's current value (its default when unset). */
  value: (p: ParamInfo) => number;
  /** Several params as one `set_params` (one undo step). */
  setMany: (values: Record<string, number>) => void;
}

/** One entry in the registry: does it suit this device, and how it draws. */
export interface DeviceView {
  name: string;
  matches: (info: DeviceInfo) => boolean;
  component: ComponentType<DeviceViewProps>;
}
