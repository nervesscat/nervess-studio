import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { AudioInfo, DiskInfo } from "../../api/types";
import { subscribeAudio } from "../../api/audioPoll";

const DISK_MS = 15000;

/** The output (the shared poll, each second) and the projects drive (every 15 s); null until known. */
export function useStatusInfo(): { audio: AudioInfo | null; disk: DiskInfo | null } {
  const [audio, setAudio] = useState<AudioInfo | null>(null);
  const [disk, setDisk] = useState<DiskInfo | null>(null);
  useEffect(() => {
    let alive = true;
    const pollDisk = () => {
      if (document.hidden) return;
      api.disk().then(
        (d) => alive && setDisk(d),
        () => alive && setDisk(null),
      );
    };
    pollDisk();
    const unsubscribe = subscribeAudio((a) => alive && setAudio(a));
    const d = setInterval(pollDisk, DISK_MS);
    return () => {
      alive = false;
      unsubscribe();
      clearInterval(d);
    };
  }, []);
  return { audio, disk };
}
