// General MIDI percussion names (channel 10, keys 35..81) for the piano roll's drum map mode,
// and the kit pieces its rows always show. No React, no canvas.

/** [full name, short label for the narrow key strip], from key 35 up. */
const GM: readonly (readonly [string, string])[] = [
  ["Acoustic Bass Drum", "Kick 2"],
  ["Bass Drum 1", "Kick"],
  ["Side Stick", "Rim"],
  ["Acoustic Snare", "Snare"],
  ["Hand Clap", "Clap"],
  ["Electric Snare", "Snare 2"],
  ["Low Floor Tom", "Tom LF"],
  ["Closed Hi-Hat", "Hat C"],
  ["High Floor Tom", "Tom HF"],
  ["Pedal Hi-Hat", "Hat P"],
  ["Low Tom", "Tom L"],
  ["Open Hi-Hat", "Hat O"],
  ["Low-Mid Tom", "Tom LM"],
  ["Hi-Mid Tom", "Tom HM"],
  ["Crash Cymbal 1", "Crash"],
  ["High Tom", "Tom H"],
  ["Ride Cymbal 1", "Ride"],
  ["Chinese Cymbal", "China"],
  ["Ride Bell", "Bell"],
  ["Tambourine", "Tamb"],
  ["Splash Cymbal", "Splash"],
  ["Cowbell", "Cowbell"],
  ["Crash Cymbal 2", "Crash 2"],
  ["Vibraslap", "Vibra"],
  ["Ride Cymbal 2", "Ride 2"],
  ["Hi Bongo", "Bongo H"],
  ["Low Bongo", "Bongo L"],
  ["Mute Hi Conga", "Conga M"],
  ["Open Hi Conga", "Conga H"],
  ["Low Conga", "Conga L"],
  ["High Timbale", "Timb H"],
  ["Low Timbale", "Timb L"],
  ["High Agogo", "Agogo H"],
  ["Low Agogo", "Agogo L"],
  ["Cabasa", "Cabasa"],
  ["Maracas", "Maracas"],
  ["Short Whistle", "Whistle S"],
  ["Long Whistle", "Whistle L"],
  ["Short Guiro", "Guiro S"],
  ["Long Guiro", "Guiro L"],
  ["Claves", "Claves"],
  ["Hi Wood Block", "Wood H"],
  ["Low Wood Block", "Wood L"],
  ["Mute Cuica", "Cuica M"],
  ["Open Cuica", "Cuica O"],
  ["Mute Triangle", "Tri M"],
  ["Open Triangle", "Tri O"],
];

export const GM_FIRST = 35;
export const GM_LAST = GM_FIRST + GM.length - 1;

/** The GM name of a drum key ("Acoustic Snare" for 38), or null outside 35..81. */
export function drumName(pitch: number): string | null {
  return pitch >= GM_FIRST && pitch <= GM_LAST ? GM[pitch - GM_FIRST][0] : null;
}

/** A label that fits the key strip ("Snare" for 38), or null outside 35..81. */
export function drumLabel(pitch: number): string | null {
  return pitch >= GM_FIRST && pitch <= GM_LAST ? GM[pitch - GM_FIRST][1] : null;
}

/** The kit's common pieces: the rows drum map mode shows even when no note uses them. */
export const DRUM_KIT: readonly number[] = [36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 56];

/** Whether an instrument kind is a drum machine or kit (`synth.drums`, `synth.drumkit`...). */
export const isDrumKind = (kind: string | null | undefined): boolean => !!kind && kind.toLowerCase().includes("drum");
