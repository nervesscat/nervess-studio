import { useState } from "react";
import type { Command, Id, MixerScene, Project } from "../../api/types";
import { useStudio } from "../../store";
import { askText } from "../../overlays/questions";
import { sceneChanges } from "./console";

/** The mixer header's scenes: store the console, recall, update, rename or remove a scene. */
export function Scenes({ project }: { project: Project }) {
  const run = useStudio((s) => s.run);
  const scenes = project.scenes ?? [];
  const [picked, setPicked] = useState<Id | null>(null);
  const current = scenes.find((s) => s.id === picked) ?? scenes[scenes.length - 1];
  const changes = current ? sceneChanges(project, current) : 0;
  const rename = async (s: MixerScene) => {
    const name = (await askText("Scene name", s.name, "Rename"))?.trim();
    if (name && name !== s.name) void run({ type: "rename_mixer_scene", scene: s.id, name });
  };
  return (
    <span className="mx-scenes" role="group" aria-label="Mixer scenes">
      <button
        className="mx-head-btn"
        title="Store the console as a new scene: every level, pan, mute, solo, trim, width, send and VCA"
        onClick={() =>
          void run({ type: "save_mixer_scene", name: null, scene: null }).then((c) => {
            const id = c[0]?.[0];
            if (id !== undefined) setPicked(id);
          })
        }
      >
        Store
      </button>
      {current && (
        <>
          <select
            className="mx-scene-pick"
            value={current.id}
            aria-label="Scene"
            title={`The scene to recall: ${current.name}`}
            onKeyDown={(e) => e.stopPropagation()}
            onChange={(e) => setPicked(Number(e.target.value))}
          >
            {scenes.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
          <button
            className="mx-head-btn"
            disabled={changes === 0}
            title={changes ? `Recall ${current.name}: ${changes} strip${changes === 1 ? "" : "s"} change (one undo step)` : `${current.name} is what the console shows`}
            onClick={() => void run({ type: "recall_mixer_scene", scene: current.id })}
          >
            Recall
          </button>
          <button className="mx-head-btn" title={`Update ${current.name} to the console as it is`} onClick={() => void run({ type: "save_mixer_scene", name: null, scene: current.id })}>
            Update
          </button>
          <button className="mx-head-btn" title={`Rename ${current.name}`} onClick={() => void rename(current)}>
            Rename…
          </button>
          <button className="mx-head-btn" title={`Remove ${current.name}`} aria-label={`Remove ${current.name}`} onClick={() => void run({ type: "remove_mixer_scene", scene: current.id })}>
            ×
          </button>
        </>
      )}
    </span>
  );
}

/** Shift+1..9 recall the first nine scenes, in the order they were stored. */
export function sceneKeys(scenes: readonly MixerScene[]): { keys: string; label: string; command: Command }[] {
  return scenes.slice(0, 9).map((s, i) => ({
    keys: `Shift+${i + 1}`,
    label: `Recall mixer scene ${i + 1} (${s.name})`,
    command: { type: "recall_mixer_scene", scene: s.id },
  }));
}
