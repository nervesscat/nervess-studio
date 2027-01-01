import type { Device } from "../../api/types";
import { useStudio } from "../../store";
import { keyChoices, keyCommand } from "./sidechain";

/** The effect's sidechain (key) input: its own signal, or another track's. Feedback routes are refused by the studio. */
export function SidechainPicker({ device, label = "Key" }: { device: Device; /** What stands before the menu. */ label?: string }) {
  const project = useStudio((s) => s.project);
  const run = useStudio((s) => s.run);
  if (!project) return null;
  const choices = keyChoices(project, device.id);
  const current = device.sidechain ?? null;
  return (
    <label className="rack-key" title="Sidechain: the signal this effect listens to (after that track's effects, before its fader)">
      <span>{label}</span>
      <select
        className="w-select"
        value={current ?? ""}
        aria-label={`${device.name} sidechain`}
        onKeyDown={(e) => e.stopPropagation()}
        onChange={(e) => {
          const cmd = keyCommand(device, e.target.value === "" ? null : Number(e.target.value));
          if (cmd) void run(cmd);
        }}
      >
        {choices.map((c) => (
          <option key={c.id ?? "own"} value={c.id ?? ""}>
            {c.name}
          </option>
        ))}
      </select>
    </label>
  );
}
