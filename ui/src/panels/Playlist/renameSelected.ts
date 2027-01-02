import { askText } from "../../overlays/questions";
import { useStudio } from "../../store";
import { renameClips } from "./renameClips";

/** Asks for a track's new name. */
export async function renameTrack(id: number) {
  const track = useStudio.getState().project?.tracks.find((t) => t.id === id);
  if (!track) return;
  const name = (await askText("Track name", track.name, "Rename"))?.trim();
  if (name && name !== track.name) void useStudio.getState().run({ type: "rename_track", track: track.id, name });
}

/**
 * Asks for a new name for what is selected in the playlist: the clips, else the track. Clips stay
 * selected when the header of another track is clicked; the track is what was picked last then.
 */
export async function renameSelected() {
  const { project, selectedClip, selectedClips, selectedTrack, run } = useStudio.getState();
  const ids = selectedClips.length ? selectedClips : [selectedClip];
  const clips = project?.clips.filter((c) => ids.includes(c.id)) ?? [];
  if (!clips.length || (selectedTrack !== null && !clips.some((c) => c.track === selectedTrack))) return selectedTrack !== null ? renameTrack(selectedTrack) : undefined;
  await renameClips(clips, askText, run);
}
