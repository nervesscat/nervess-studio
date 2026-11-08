// Runs an audio tool from a panel: a failure shows in the studio's error toast (as a failed
// command does), a success says what it made and selects the clips it made. The project itself
// arrives over the socket, as after any edit (and is fetched when there is something to select).

import { audioTool, madeClips, replyNotice, type AudioToolArgs, type AudioToolName, type AudioToolReply } from "../api/audioTools";
import { api } from "../api/client";
import { toast } from "../overlays/toasts";
import { useStudio } from "../store";

export async function runAudioTool<T extends AudioToolName>(
  tool: T,
  args: AudioToolArgs<T>,
  opts: { select?: boolean } = {},
): Promise<AudioToolReply<T> | null> {
  const { setError, select, setProject } = useStudio.getState();
  try {
    const reply = await audioTool(tool, args);
    setError(null);
    const notice = replyNotice(tool, reply);
    if (notice) toast(notice, "success");
    const made = madeClips(tool, reply);
    if ((opts.select ?? true) && made.length) {
      // The socket's copy of the project may land after the reply (and would drop a selection
      // of clips it does not have yet): take the project now.
      setProject(await api.project());
      const clip = useStudio.getState().project?.clips.find((c) => c.id === made[0]);
      select({ selectedClips: made, selectedClip: made[0], ...(clip ? { selectedTrack: clip.track } : {}) });
    }
    return reply;
  } catch (e) {
    setError(e instanceof Error ? e.message : String(e));
    return null;
  }
}
