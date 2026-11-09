import type { AutomationMode, Id } from "../../api/types";
import { MODES, setMode } from "../../automation/modes";
import { useStudio } from "../../store";

/** A channel's automation mode, as on a console strip: Off, Read, Touch, Latch, Write, Trim. */
export function AutoMode({ track, name, mode }: { track: Id | null; name: string; mode: AutomationMode }) {
  const run = useStudio((s) => s.run);
  const help = MODES.find((m) => m.mode === mode)?.help ?? "";
  return (
    <select
      className={`mx-automode is-${mode}`}
      value={mode}
      title={`Automation mode. ${help}`}
      aria-label={`${name} automation mode`}
      onChange={(e) => void run(setMode(track, e.target.value as AutomationMode))}
      onKeyDown={(e) => e.stopPropagation()}
    >
      {MODES.map((m) => (
        <option key={m.mode} value={m.mode} title={m.help}>
          {m.label}
        </option>
      ))}
    </select>
  );
}
