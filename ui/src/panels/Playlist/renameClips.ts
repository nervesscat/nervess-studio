import type { Clip, Command } from "../../api/types";
import type { Ask } from "./linkMenu";

/** Asks for one name for `clips`, offering the first one's; they all get it in one step. */
export async function renameClips(clips: readonly Clip[], ask: Ask, run: (...commands: Command[]) => unknown) {
  const name = (await ask(clips.length > 1 ? `Name of the ${clips.length} clips` : "Clip name", clips[0].name, "Rename"))?.trim();
  const other = name ? clips.filter((c) => c.name !== name) : [];
  if (other.length) run(...other.map((c): Command => ({ type: "rename_clip", clip: c.id, name: name! })));
}
