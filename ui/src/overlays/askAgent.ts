// What an "Ask the agent" request carries into the action log. Pure.

export interface RequestContext {
  selectedTrack: number | null;
  selectedClips: readonly number[];
  selectedDevice: number | null;
  transport: { position_beats: number };
}

/** The event detail: the words, plus what the human had selected and where the playhead was. */
export function requestDetail(text: string, s: RequestContext) {
  const out: Record<string, unknown> = { text: text.trim(), position_beats: Math.round(s.transport.position_beats * 1000) / 1000 };
  if (s.selectedTrack !== null) out.track = s.selectedTrack;
  if (s.selectedClips.length) out.clips = [...s.selectedClips];
  if (s.selectedDevice !== null) out.device = s.selectedDevice;
  return out;
}
