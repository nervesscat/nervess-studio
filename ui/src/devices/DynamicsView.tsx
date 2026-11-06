import { GrMeter } from "./GrMeter";
import type { DeviceViewProps } from "./types";

/**
 * Dynamics without a single transfer curve (a limiter, gate, de-esser, multiband, glue
 * compressor with stepped ratios): the live gain-reduction meter on its own.
 */
export function DynamicsView({ device }: DeviceViewProps) {
  return (
    <div className="dv-gr dv-gr-solo" aria-label="Gain reduction">
      <div className="dv-gr-title">GR</div>
      <GrMeter device={device.id} />
    </div>
  );
}
