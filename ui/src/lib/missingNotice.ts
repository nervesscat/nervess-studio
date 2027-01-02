import { useEffect } from "react";
import { toast } from "../overlays/toasts";
import { useStudio } from "../store";
import { missingDevices, missingNotice } from "./missingDevices";

/** When a song is opened that needs a plugin this computer does not have, says so once. */
export function useMissingNotice() {
  const file = useStudio((s) => s.project?.file?.path ?? null);
  const listed = useStudio((s) => s.devices.length > 0);
  useEffect(() => {
    const { project, devices } = useStudio.getState();
    if (!file || !listed || !project) return;
    const missing = missingDevices(project, devices);
    if (!missing.length) return;
    const { device, track } = missing[0];
    const show = () => {
      const s = useStudio.getState();
      s.select({ selectedTrack: track, selectedDevice: device.id });
      s.setUi({ bottomOpen: true, bottomTab: "rack" });
    };
    toast(missingNotice(missing), "error", { label: "Show", run: show });
  }, [file, listed]);
}
