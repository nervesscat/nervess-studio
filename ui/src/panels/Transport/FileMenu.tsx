import { useEffect, useRef, useState } from "react";
import { api } from "../../api/client";
import type { FileEntry } from "../../api/types";
import { formatCombo } from "../../shortcuts";
import { download, fileSafe, importFiles } from "../../lib/files";
import { beatsPerBar, snapTo } from "../../lib/time";
import { currentBeat, useStudio } from "../../store";

/** The File menu: new, open, recent, save, save as. */
export function FileMenu() {
  const [open, setOpen] = useState(false);
  const [recent, setRecent] = useState<FileEntry[]>([]);
  const [pos, setPos] = useState({ left: 0, top: 0 });
  const btn = useRef<HTMLButtonElement>(null);
  const midiInput = useRef<HTMLInputElement>(null);
  const st = useStudio.getState;

  useEffect(() => {
    if (!open) return;
    api.files.recent().then((r) => setRecent(r.slice(0, 8)), () => setRecent([]));
    const r = btn.current?.getBoundingClientRect();
    if (r) setPos({ left: r.left, top: r.bottom + 2 });
    const close = (e: PointerEvent) => {
      if (!(e.target as HTMLElement).closest(".fm-menu, .fm-btn")) setOpen(false);
    };
    window.addEventListener("pointerdown", close);
    return () => window.removeEventListener("pointerdown", close);
  }, [open]);

  const act = (f: () => unknown) => () => {
    setOpen(false);
    void f();
  };
  const fail = (e: unknown) => st().setError(e instanceof Error ? e.message : String(e));

  const item = (label: string, keys: string | null, f: () => unknown) => (
    <button className="fm-item" onClick={act(f)}>
      <span>{label}</span>
      {keys && <kbd>{formatCombo(keys)}</kbd>}
    </button>
  );

  return (
    <>
      <button ref={btn} className={`fm-btn${open ? " on" : ""}`} onClick={() => setOpen(!open)} title="File">
        File
      </button>
      <input
        ref={midiInput}
        type="file"
        accept=".mid,.midi,audio/midi,.wav,audio/wav"
        multiple
        hidden
        onChange={(e) => {
          const files = [...(e.target.files ?? [])];
          e.target.value = "";
          const p = st().project;
          // At the bar of the playhead (the file's tempo is taken into an empty project at 0).
          const at = p ? snapTo(currentBeat(), beatsPerBar(p.time_signature), "floor") : 0;
          const { selectedTrack } = st();
          const track = p?.tracks.find((t) => t.id === selectedTrack) ?? null;
          if (files.length) void importFiles(files, { midiAt: at, audioAt: at, track });
        }}
      />
      {open && (
        <div className="fm-menu" style={pos}>
          {item("New project", null, () => {
            const dirty = st().project?.file?.dirty;
            if (dirty && !confirm("Start a new project? The current one has unsaved changes (they are autosaved).")) return;
            return api.files.new().catch(fail);
          })}
          {item("Open…", "Ctrl+O", () => st().setDialog("open"))}
          {recent.length > 0 && <div className="fm-sep">Recent</div>}
          {recent.map((f) => (
            <button key={f.path} className="fm-item fm-recent" title={f.path} onClick={act(() => api.files.open(f.path).catch(fail))}>
              <span>{f.name}</span>
            </button>
          ))}
          <div className="fm-sep" />
          {item("Save", "Ctrl+S", () => st().saveProject())}
          {item("Save as…", "Ctrl+Shift+S", () => st().setDialog("saveAs"))}
          <div className="fm-sep" />
          {item("Import MIDI or audio…", null, () => midiInput.current?.click())}
          {item("Export MIDI", null, async () => {
            try {
              download(await api.exportMidi(), `${fileSafe(st().project?.name ?? "")}.mid`);
            } catch (e) {
              fail(e);
            }
          })}
          {item("Export audio (WAV)…", "Ctrl+Shift+E", () => st().setDialog("export"))}
          <div className="fm-sep" />
          {item("Keyboard shortcuts", "F1", () => st().setUi({ helpOpen: true }))}
        </div>
      )}
    </>
  );
}
