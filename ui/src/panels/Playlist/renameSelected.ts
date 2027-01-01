import { askText } from "../../overlays/questions";
import { useStudio } from "../../store";

/** Asks for a track's new name. */
export async function renameTrack(id: number) {
  const track = useStudio.getState().project?.tracks.find((t) => t.id === id);
  if (!track) return;
  const name = (await askText("Track name", track.name, "Rename"))?.trim();
  if (name && name !== track.name) void useStudio.getState().run({ type: "rename_track", track: track.id, name });
}

/**
 * Asks for a new name for what is selected in the playlist: the clip, else the track. A clip stays
 * selected when the header of another track is clicked; the track is what was picked last then.
 */
export async function renameSelected() {
  const { project, selectedClip, selectedTrack, run } = useStudio.getState();
  const clip = project?.clips.find((c) => c.id === selectedClip);
  if (!clip || (selectedTrack !== null && clip.track !== selectedTrack)) return selectedTrack !== null ? renameTrack(selectedTrack) : undefined;
  const name = (await askText("Clip name", clip.name, "Rename"))?.trim();
  if (name && name !== clip.name) void run({ type: "rename_clip", clip: clip.id, name });
}
