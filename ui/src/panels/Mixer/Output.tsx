import type { Id } from "../../api/types";
import { useStudio } from "../../store";
import { outputChoices } from "./output";

/** The strip's output: the master or a group (bus), as in a console's output section. */
export function Output({ track, name }: { track: Id; name: string }) {
  const project = useStudio((s) => s.project);
  const run = useStudio((s) => s.run);
  if (!project) return null;
  const t = project.tracks.find((x) => x.id === track);
  if (!t) return null;
  const choices = outputChoices(project, track);
  const current = t.group ?? null;
  return (
    <select
      className="mx-output"
      value={current ?? ""}
      disabled={choices.length < 2}
      title={`${name}: output to ${choices.find((c) => c.id === current)?.name ?? "Master"}`}
      aria-label={`${name} output`}
      onKeyDown={(e) => e.stopPropagation()}
      onChange={(e) => {
        const group = e.target.value === "" ? null : Number(e.target.value);
        if (group !== current) void run({ type: "set_track_group", track, group });
      }}
    >
      {choices.map((c) => (
        <option key={c.id ?? "master"} value={c.id ?? ""}>
          → {c.name}
        </option>
      ))}
    </select>
  );
}
