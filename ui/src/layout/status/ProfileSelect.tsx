import { useEffect, useState } from "react";
import type { PerformanceProfile, ProfileStatus } from "../../api/types";
import { changeProfile, loadProfile, onProfile, PROFILE_HINT, PROFILE_LABEL, profileStatus } from "./profile";

const NAMES: PerformanceProfile[] = ["draft", "balanced", "quality", "precise"];

/**
 * The live performance profile, in the status bar: how much CPU the studio spends on what is
 * heard while playing. Renders and exports always use Precise. Changing it is logged.
 */
export function ProfileSelect() {
  const [status, setStatus] = useState<ProfileStatus | null>(profileStatus());
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    const off = onProfile(setStatus);
    void loadProfile();
    return off;
  }, []);
  const current = status?.profile ?? "balanced";
  return (
    <label className="status-seg status-profile" title={PROFILE_HINT[current]} data-hint={PROFILE_HINT[current]}>
      Performance
      <select
        value={current}
        disabled={!status}
        onChange={(e) => {
          setError(null);
          changeProfile(e.target.value as PerformanceProfile).catch(() => setError("Could not change the profile"));
        }}
        aria-label="Performance profile"
      >
        {NAMES.map((n) => (
          <option key={n} value={n}>
            {PROFILE_LABEL[n]}
          </option>
        ))}
      </select>
      {status?.saved === false && <span className="status-dim" title={status.save_error}>this run</span>}
      {error && <span className="status-dim">{error}</span>}
    </label>
  );
}
