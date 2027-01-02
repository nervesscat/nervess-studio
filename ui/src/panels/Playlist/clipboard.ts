// The playlist's clip clipboard: copies are snapshots, so a cut clip (or one edited or deleted
// since) still pastes as it was copied. Pure.

import type { Clip, Command, Id, Track } from "../../api/types";
import { roundBeats } from "../../lib/time";

/** What a clip needs from its track: MIDI on instrument tracks, audio on audio tracks. */
const fits = (c: Clip, t: Pick<Track, "kind">) => (c.content.type === "midi" ? t.kind === "instrument" : t.kind === "audio");

/**
 * The track to paste onto: the selected one when everything copied came from a single track and
 * fits on the selected one (copy a bass line, select another synth track, paste); otherwise
 * `null`, and each clip goes back to its own track.
 */
export function pasteTarget(snaps: readonly Clip[], selected: Id | null, tracks: readonly Track[]): Id | null {
  if (!snaps.length || selected === null) return null;
  const from = new Set(snaps.map((c) => c.track));
  if (from.size !== 1 || from.has(selected)) return null;
  const t = tracks.find((x) => x.id === selected);
  return t && snaps.every((c) => fits(c, t)) ? t.id : null;
}

/** A track clips were copied from: what it takes to find its like in another song, or to make one. */
export type CopiedTrack = Pick<Track, "id" | "name" | "kind" | "color">;

/**
 * Where the clips of each copied track go when that track is not here (another song is open, or it
 * was deleted): onto the track of the same name that can hold them, each used once; `null` where
 * there is none and a new track has to be made.
 */
export function tracksHere(snaps: readonly Clip[], from: readonly CopiedTrack[], tracks: readonly Track[]): Map<Id, Id | null> {
  const out = new Map<Id, Id | null>();
  const key = (name: string) => name.trim().toLowerCase();
  for (const f of from) {
    const mine = snaps.filter((c) => c.track === f.id);
    const like = tracks.find((t) => key(t.name) === key(f.name) && ![...out.values()].includes(t.id) && mine.every((c) => fits(c, t)));
    out.set(f.id, like?.id ?? null);
  }
  return out;
}

const same = (a: Clip, b: Clip) => JSON.stringify(a) === JSON.stringify(b);

export interface PastePlan {
  /** One command per pasted clip, run as one batch; each creates the clip. */
  first: Command[];
  /** Fills the clips that were made from scratch, given `first`'s created ids (in order). */
  second: (ids: readonly (Id | undefined)[]) => Command[];
}

/**
 * Pasting `snaps` so the earliest starts at `at`, keeping their spacing. A clip that still exists
 * unchanged on the track it goes to is duplicated (one command, everything kept); any other is
 * made again from its snapshot: an empty clip, then its notes or its audio settings.
 */
export function pastePlan(
  snaps: readonly Clip[],
  at: number,
  live: readonly Clip[],
  tracks: readonly Pick<Track, "id" | "kind">[],
  target: Id | null,
): PastePlan {
  const first: Command[] = [];
  const fill: ((id: Id) => Command[])[] = [];
  if (!snaps.length) return { first, second: () => [] };
  const origin = Math.min(...snaps.map((c) => c.start));
  for (const s of snaps) {
    const track = tracks.find((t) => t.id === (target ?? s.track));
    if (!track || !fits(s, track)) continue;
    const start = roundBeats(Math.max(0, at + s.start - origin));
    const now = live.find((c) => c.id === s.id);
    if (now && now.track === track.id && same(now, s)) {
      first.push({ type: "duplicate_clip", clip: s.id, start });
      fill.push(() => []);
      continue;
    }
    const c = s.content;
    if (c.type === "midi") {
      first.push({ type: "add_midi_clip", track: track.id, start, length: s.length, name: s.name });
      const notes = c.notes.map(({ pitch, start, length, velocity }) => ({ pitch, start, length, velocity }));
      fill.push((id) => (notes.length ? [{ type: "set_notes", clip: id, notes }] : []));
    } else {
      first.push({ type: "add_audio_clip", track: track.id, start, length: s.length, source: c.source, name: s.name });
      const props = c.props;
      fill.push((id) => [
        {
          type: "set_audio_clip",
          clip: id,
          offset_seconds: c.offset_seconds,
          gain_db: c.gain_db,
          fade_in_beats: c.fade_in_beats,
          fade_out_beats: c.fade_out_beats,
        },
        ...(props
          ? [
              {
                type: "set_audio_clip_props",
                clip: id,
                fade_in_curve: props.fade_in_curve,
                fade_out_curve: props.fade_out_curve,
                reversed: props.reversed,
                reverse_anchor: props.reverse_anchor,
                normalize: props.normalize,
                normalize_peak_db: props.normalize_peak_db,
                normalize_mode: props.normalize_mode,
                normalize_loudness_db: props.normalize_loudness_db,
                remove_dc: props.remove_dc,
              },
              ...(props.gain_envelope?.length
                ? [{ type: "set_clip_gain_envelope", clip: id, points: props.gain_envelope }]
                : []),
            ]
          : []),
      ]);
    }
  }
  const second = (ids: readonly (Id | undefined)[]) =>
    fill.flatMap((f, i) => {
      const id = ids[i];
      return id === undefined ? [] : f(id);
    });
  return { first, second };
}
