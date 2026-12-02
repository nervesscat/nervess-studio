import { useEffect, useState, type ReactNode } from "react";
import type { Device } from "../../api/types";
import { Select, type SelectOption } from "../../components/Select";
import { soundfontsApi, type SoundfontPresets } from "../../api/soundfonts";
import { useStudio } from "../../store";

/** The option value for a stored preset that names nothing in the file: selecting it does nothing. */
export const UNKNOWN_PRESET = "unknown";

/**
 * The dropdown's options for a listing and the stored `sf2_preset`. Options are the presets by
 * index (the first is labelled "(first)"); a stored value the file does not name stays selected
 * as an extra option, so nothing is silently replaced.
 */
export function presetOptions(listing: SoundfontPresets, stored: string): { options: SelectOption<string>[]; selected: string } {
  const options: SelectOption<string>[] = listing.presets.map((p) => ({
    value: String(p.index),
    label: p.index === 0 ? `${p.name} (first)` : p.name,
  }));
  if (listing.selected !== null) return { options, selected: String(listing.selected) };
  if (stored.trim() !== "") options.push({ value: UNKNOWN_PRESET, label: `${stored} (not in this file)` });
  return { options, selected: UNKNOWN_PRESET };
}

/** The `sf2_preset` value to store for a picked preset: empty for the first, else `bank:program`. */
export function storedValueFor(listing: SoundfontPresets, index: number): string {
  const p = listing.presets[index];
  if (!p || index === 0) return "";
  return `${p.bank}:${p.program}`;
}

/**
 * The `sf2_preset` row of a multisampler whose `sf2` is set: a dropdown of the SoundFont's
 * presets. While loading, or when the listing fails, it shows `fallback` (the text input).
 */
export function Sf2PresetField({ device, value, fallback }: { device: Device; value: string; fallback: (error?: string) => ReactNode }) {
  const run = useStudio((s) => s.run);
  const sf2 = device.data.sf2 ?? "";
  const [state, setState] = useState<{ listing?: SoundfontPresets; error?: string }>({});

  useEffect(() => {
    let live = true;
    setState({});
    soundfontsApi
      .presets(sf2, value)
      .then((listing) => live && setState({ listing }))
      .catch((e: unknown) => live && setState({ error: e instanceof Error ? e.message : String(e) }));
    return () => {
      live = false;
    };
    // The listing depends on the file and on the stored preset (which picks the selected entry).
  }, [sf2, value]);

  if (!state.listing || state.listing.presets.length === 0) {
    return <>{fallback(state.error)}</>;
  }
  const listing = state.listing;
  const { options, selected } = presetOptions(listing, value);
  return (
    <Select
      value={selected}
      title="SoundFont preset"
      label="sf2_preset"
      options={options}
      onChange={(v) => {
        if (v === UNKNOWN_PRESET) return;
        void run({ type: "set_device_data", device: device.id, key: "sf2_preset", value: storedValueFor(listing, Number(v)) });
      }}
    />
  );
}
