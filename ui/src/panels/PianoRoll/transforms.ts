// The piano roll's Transform menu: the studio's music tools (the same ones agents use over MCP)
// run on the whole clip as one undo step, in the key the roll's scale highlight shows.

import { NOTE_NAMES } from "./geometry";

export interface Transform {
  label: string;
  /** The music tool (`POST /api/music/{tool}`). */
  tool: string;
  /** Arguments besides `clip` and `key`. */
  args: Record<string, unknown>;
}

export interface TransformGroup {
  label: string;
  items: Transform[];
}

const melodic = (label: string, mode: string, more: Record<string, unknown> = {}): Transform => ({ label, tool: "melodic_transform", args: { mode, ...more } });

export const TRANSFORMS: readonly TransformGroup[] = [
  {
    label: "Melody",
    items: [
      melodic("Retrograde (pitches backwards)", "retrograde"),
      melodic("Invert", "invert"),
      melodic("Invert in key", "invert_diatonic"),
      melodic("Augment ×2", "augment", { factor: 2 }),
      melodic("Diminish ×½", "diminish", { factor: 0.5 }),
      melodic("Sequence up a step", "sequence", { steps: 1, repeats: 1 }),
      melodic("Vary", "vary", { amount: 0.3 }),
      { label: "Fit to key", tool: "fit_to_scale", args: {} },
    ],
  },
  {
    label: "Harmonise",
    items: [
      { label: "3rd above", tool: "harmonize", args: { intervals: [2] } },
      { label: "3rd below", tool: "harmonize", args: { intervals: [-2] } },
      { label: "6th below", tool: "harmonize", args: { intervals: [-5] } },
      { label: "Octave above", tool: "harmonize", args: { intervals: [7] } },
      { label: "Triad (3rd + 5th)", tool: "harmonize", args: { intervals: [2, 4] } },
    ],
  },
  {
    label: "Voicing",
    items: [
      { label: "Drop 2", tool: "revoice_chords", args: { voicing: "drop2" } },
      { label: "Drop 3", tool: "revoice_chords", args: { voicing: "drop3" } },
      { label: "Close", tool: "revoice_chords", args: { voicing: "close" } },
      { label: "Spread", tool: "revoice_chords", args: { voicing: "spread" } },
      { label: "Voice leading", tool: "revoice_chords", args: { voicing: "voice_lead" } },
    ],
  },
  {
    label: "Groove",
    items: [
      { label: "MPC swing 58%", tool: "apply_groove", args: { groove: "mpc_58" } },
      { label: "MPC swing 62%", tool: "apply_groove", args: { groove: "mpc_62" } },
      { label: "Triplet shuffle", tool: "apply_groove", args: { groove: "mpc_66" } },
      { label: "8th swing", tool: "apply_groove", args: { groove: "swing8_58" } },
      { label: "Laid back", tool: "apply_groove", args: { groove: "laid_back" } },
      { label: "Push", tool: "apply_groove", args: { groove: "push" } },
    ],
  },
];

/** The key the music tools take for the roll's highlight ("C# dorian"); Chromatic is the root's major. */
export function keyName(root: number, scale: string): string {
  const tonic = NOTE_NAMES[((root % 12) + 12) % 12];
  const s = scale === "Chromatic" ? "major" : scale.toLowerCase();
  return `${tonic} ${s}`;
}

/** The tool's arguments for a clip in a key. */
export const transformArgs = (t: Transform, clip: number, root: number, scale: string): Record<string, unknown> => ({
  ...t.args,
  clip,
  key: keyName(root, scale),
});
