import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { AudioInfo, DiskInfo } from "../../api/types";

const AUDIO_MS = 1000;
const DISK_MS = 15000;

/** The output (polled each second) and the projects drive (every 15 s); null until known. */
export function useStatusInfo(): { audio: AudioInfo | null; disk: DiskInfo | null } {
  const [audio, setAudio] = useState<AudioInfo | null>(null);
  const [disk, setDisk] = useState<DiskInfo | null>(null);
  useEffect(() => {
    let alive = true;
    const pollAudio = () => {
      if (document.hidden) return;
      api.audio().then(
        (a) => alive && setAudio(a),
        () => alive && setAudio(null),
      );
    };
    const pollDisk = () => {
      if (document.hidden) return;
      api.disk().then(
        (d) => alive && setDisk(d),
        () => alive && setDisk(null),
      );
    };
    pollAudio();
    pollDisk();
    const a = setInterval(pollAudio, AUDIO_MS);
    const d = setInterval(pollDisk, DISK_MS);
    return () => {
      alive = false;
      clearInterval(a);
      clearInterval(d);
    };
  }, []);
  return { audio, disk };
}
