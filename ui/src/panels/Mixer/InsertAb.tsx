import type { Device, DeviceInfo } from "../../api/types";
import { abHeard, abSwitch } from "../DeviceRack/helpers";
import { setAb, useAb } from "../DeviceRack/abStore";
import { useStudio } from "../../store";

/**
 * An insert slot's A/B switch: the same compare the rack's device card has (shared state), so
 * a sound can be flipped between two settings from the mixer. Shown once the device has a B,
 * or on hover; one click is one command.
 */
export function InsertAb({ device, info }: { device: Device; info: DeviceInfo | undefined }) {
  const run = useStudio((s) => s.run);
  const ab = abHeard(useAb(device.id), device, info);
  if (!info || info.params.length === 0) return null;
  const other = ab.active === "a" ? "B" : "A";
  return (
    <span
      className={`mx-ab${ab.b ? " is-set" : ""}${ab.active === "b" ? " is-b" : ""}`}
      role="button"
      aria-label={`${device.name} A/B: switch to ${other}`}
      title={`A/B compare: on ${ab.active.toUpperCase()}, click for ${other} (${ab.b ? "keeps" : "starts"} it as the other setting)`}
      onClick={(e) => {
        e.stopPropagation();
        const { ab: next, command } = abSwitch(ab, device, info);
        setAb(device.id, next);
        if (command) void run(command);
      }}
    >
      {ab.active.toUpperCase()}
    </span>
  );
}
