import type { Track } from "../../api/types";

/** The icons a track can show, by name, drawn in a 16×16 box with the strip's text colour. */
export const ICONS: Record<string, { label: string; d: string }> = {
  kick: { label: "Kick", d: "M8 2a6 6 0 1 0 0 12A6 6 0 0 0 8 2zm0 3a3 3 0 1 1 0 6 3 3 0 0 1 0-6z" },
  snare: { label: "Snare", d: "M2 5h12v6H2zM2 5l3 6M6 5l3 6M10 5l3 6" },
  hats: { label: "Hats", d: "M1 6h14M3 6l5-2 5 2M1 10h14M3 10l5 2 5-2M8 4v10" },
  drums: { label: "Drums", d: "M2 7h7v6H2zM10 4a3 3 0 1 1 0 6M12 2l2-1M4 7l-2-4" },
  perc: { label: "Percussion", d: "M5 2h6l1 12H4zM5 6h6" },
  bass: { label: "Bass", d: "M3 13l7-7M10 6l2-4 2 1-2 4zM2 11l3 3M4 9l3 3" },
  keys: { label: "Keys", d: "M1 4h14v9H1zM4 4v5M7 4v5M10 4v5M13 4v5M5.5 9v4M8.5 9v4M11.5 9v4" },
  synth: { label: "Synth", d: "M1 9h3l2-5 2 9 2-7 2 3h3" },
  pad: { label: "Pad", d: "M1 10c2-5 4-5 7 0s5 5 7 0M1 6c2-3 4-3 7 0s5 3 7 0" },
  lead: { label: "Lead", d: "M2 12V4l4 8V4M9 12V4h5M9 8h4" },
  vocal: { label: "Vocal", d: "M6 2h4v7H6zM4 7a4 4 0 0 0 8 0M8 11v3M5 14h6" },
  guitar: { label: "Guitar", d: "M4 9a3 3 0 1 0 3 3l1-2 6-6-2-2-6 6zM11 3l2 2" },
  strings: { label: "Strings", d: "M5 1v14M8 1v14M11 1v14M3 5h10M3 11h10" },
  brass: { label: "Brass", d: "M1 7h8l5-4v10l-5-4H1z" },
  fx: { label: "FX", d: "M3 3h5M3 3v10M3 8h4M9 7l5 6M14 7l-5 6" },
  bus: { label: "Bus", d: "M2 3h12M2 8h12M2 13h12M8 3v10" },
  audio: { label: "Audio", d: "M1 8h2M3 5v6M5 3v10M7 6v4M9 2v12M11 5v6M13 7v2M15 8h0" },
  click: { label: "Click", d: "M5 14h6L9 2H7zM8 9l4-5" },
};

export const ICON_NAMES = Object.keys(ICONS);

/** The icon a track shows: its own, or one guessed from its kind, instrument and name. */
export function trackIcon(t: Pick<Track, "kind" | "name" | "instrument"> & { icon?: string | null }): string {
  if (t.icon && ICONS[t.icon]) return t.icon;
  if (t.kind === "return") return "fx";
  if (t.kind === "group") return "bus";
  const name = t.name.toLowerCase();
  const kind = t.instrument?.kind.toLowerCase() ?? "";
  const rules: [RegExp, string][] = [
    [/kick|\bbd\b|bass ?drum/, "kick"],
    [/snare|\bsd\b|clap/, "snare"],
    [/hat|\bhh\b|cymbal|ride/, "hats"],
    [/perc|shaker|conga|bongo|tom/, "perc"],
    [/drum|beat|kit|808|909/, "drums"],
    [/sub|bass/, "bass"],
    [/vox|vocal|voice|choir/, "vocal"],
    [/guitar|gtr/, "guitar"],
    [/string|violin|cello/, "strings"],
    [/brass|horn|trumpet/, "brass"],
    [/pad|atmo/, "pad"],
    [/lead/, "lead"],
    [/key|piano|organ|rhodes|epiano/, "keys"],
  ];
  for (const [re, icon] of rules) if (re.test(name)) return icon;
  if (/drum|808|909|sampler\.kit/.test(kind)) return "drums";
  if (/organ|piano|rhodes|epiano/.test(kind)) return "keys";
  return t.kind === "audio" ? "audio" : "synth";
}

/** A track icon as inline SVG. */
export function Icon({ name, size = 12 }: { name: string; size?: number }) {
  const icon = ICONS[name] ?? ICONS.synth;
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={1.4} strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <path d={icon.d} />
    </svg>
  );
}
