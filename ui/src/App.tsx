import { useEffect } from "react";
import { api, subscribe } from "./api/client";
import { useStudio } from "./store";
import { TransportBar } from "./panels/Transport";
import { Browser } from "./panels/Browser";
import { Playlist } from "./panels/Playlist";
import { PianoRoll } from "./panels/PianoRoll";
import { Mixer } from "./panels/Mixer";
import { DeviceRack } from "./panels/DeviceRack";
import { ActionLog } from "./panels/ActionLog";

/** The studio window: transport on top, browser left, arrangement centre, editors below. */
export function App() {
  const setProject = useStudio((s) => s.setProject);
  const setDevices = useStudio((s) => s.setDevices);
  const error = useStudio((s) => s.error);

  useEffect(() => {
    api.devices().then(setDevices).catch(() => {});
    return subscribe(setProject);
  }, [setProject, setDevices]);

  return (
    <div className="studio">
      <header className="area-transport"><TransportBar /></header>
      <aside className="area-browser"><Browser /></aside>
      <main className="area-playlist"><Playlist /></main>
      <section className="area-editor"><PianoRoll /></section>
      <section className="area-mixer"><Mixer /></section>
      <section className="area-rack"><DeviceRack /></section>
      <aside className="area-log"><ActionLog /></aside>
      {error && <div className="toast-error">{error}</div>}
    </div>
  );
}
