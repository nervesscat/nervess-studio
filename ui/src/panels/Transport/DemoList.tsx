import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { DemoEntry } from "../../api/types";
import { useStudio } from "../../store";
import { leaveSong } from "./actions";

/** The Open dialog's built-in demo songs: double-click (or Enter) opens one, unsaved. */
export function DemoList({ onOpened }: { onOpened: () => void }) {
  const [demos, setDemos] = useState<DemoEntry[]>([]);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    api.files.demos().then(setDemos, () => setDemos([]));
  }, []);
  if (!demos.length) return null;

  const open = async (d: DemoEntry) => {
    if (!(await leaveSong())) return;
    setError(null);
    try {
      await api.files.openDemo(d.id);
      useStudio.getState().note("project_open", { demo: d.id, name: d.name });
      onOpened();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <section>
      <h4>Demo songs</h4>
      <div className="fd-list" role="group" aria-label="Demo songs">
        {demos.map((d) => (
          <button
            key={d.id}
            className="fd-item"
            title={`Open “${d.name}” (unsaved: Save asks where to keep your copy)`}
            onClick={() => void open(d)}
          >
            <span className="fd-name">{d.name}</span>
            <span className="fd-path">{d.style}</span>
          </button>
        ))}
      </div>
      {error && <div className="fd-error">{error}</div>}
    </section>
  );
}
