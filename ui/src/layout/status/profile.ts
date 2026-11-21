import { api } from "../../api/client";
import type { PerformanceProfile, ProfileStatus } from "../../api/types";
import { setFrameCap } from "../../components/ticker";

/**
 * The live performance profile, per user: the status bar's selector shows it, and the UI's
 * frame loop takes its frame cap from it. Read once at start, then set from the selector.
 */
export const PROFILE_LABEL: Record<PerformanceProfile, string> = {
  draft: "Draft",
  balanced: "Balanced",
  quality: "Quality",
  precise: "Precise",
};

export const PROFILE_HINT: Record<PerformanceProfile, string> = {
  draft:
    "Lightest: 20 fps UI, 4 voices per instrument, no oversampling in the main effects, returns sleep and noise gates while stopped, 1024-frame buffer unless the config sets one. Renders stay precise.",
  balanced:
    "Default: 30 fps UI, oversampling capped at 2x, noise gated while stopped. Renders stay precise.",
  quality: "Full engine: UI at the display's rate, noise modelled while stopped, spectrum always analysed.",
  precise: "Reference: full engine, UI at the display's rate. Renders and exports use it.",
};

let listeners: ((s: ProfileStatus) => void)[] = [];
let current: ProfileStatus | null = null;

function apply(s: ProfileStatus): void {
  current = s;
  setFrameCap(s.knobs.ui_fps);
  for (const l of listeners) l(s);
}

/** Reads the profile from the studio and applies its knobs. */
export function loadProfile(): Promise<void> {
  return api.profile().then(apply, () => {});
}

/** Sets the profile (the studio logs it and saves it for this user). */
export function changeProfile(profile: PerformanceProfile): Promise<void> {
  return api.setProfile(profile).then(apply);
}

/** The current status, or `null` before the first read. */
export function profileStatus(): ProfileStatus | null {
  return current;
}

/** Calls `listener` with each new status. Returns the unsubscribe. */
export function onProfile(listener: (s: ProfileStatus) => void): () => void {
  listeners.push(listener);
  return () => {
    listeners = listeners.filter((l) => l !== listener);
  };
}
