import type { Id } from "../../api/types";
import { Toggle } from "../../components";
import { useStudio } from "../../store";

/** Mono, after a strip's width (trim, polarity and width are in its console row). The master's listens to the whole mix in mono. */
export function Mono({ track, name, on }: { track: Id | null; name: string; on: boolean }) {
  const run = useStudio((s) => s.run);
  return (
    <div className="mx-stereo">
      <Toggle
        on={on}
        label="Mono"
        color="var(--accent-2)"
        title={track === null ? "Listen to the whole mix in mono" : `${name}: sum to mono (after the width)`}
        onChange={(mono) => void run({ type: "set_channel_mono", track, mono })}
      />
    </div>
  );
}
