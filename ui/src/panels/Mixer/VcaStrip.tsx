import { useState } from "react";
import type { Project, Vca } from "../../api/types";
import { Fader, Toggle } from "../../components";
import { openContextMenu, SEPARATOR } from "../../overlays/ContextMenu";
import { useStudio } from "../../store";
import { vcaMembers } from "./console";

export interface VcaStripProps {
  vca: Vca;
  project: Project;
  faderHeight: number;
  /** The room the track strips have under their faders, px. */
  underFader: number;
  first: boolean;
  /** The mixer shows only this VCA's tracks. */
  spilled?: boolean;
  onSpill?: () => void;
}

/** A VCA fader strip: its level and mute move every track assigned to it, their faders stay. */
export function VcaStrip({ vca, project, faderHeight, underFader, first, spilled, onSpill }: VcaStripProps) {
  const run = useStudio((s) => s.run);
  const selectedTrack = useStudio((s) => s.selectedTrack);
  const [renaming, setRenaming] = useState<string | null>(null);
  const members = vcaMembers(project, vca.id);
  const selected = project.tracks.find((t) => t.id === selectedTrack);
  return (
    <div className={`mx-strip is-vca${first ? " is-first-vca" : ""}`} data-testid="mixer-vca" data-vca-id={vca.id}>
      <div className="mx-color" style={{ background: vca.color }} />
      {renaming !== null ? (
        <input
          className="mx-rename"
          autoFocus
          value={renaming}
          onChange={(e) => setRenaming(e.target.value)}
          onFocus={(e) => e.target.select()}
          onBlur={() => {
            if (renaming.trim() && renaming !== vca.name) void run({ type: "rename_vca", vca: vca.id, name: renaming.trim() });
            setRenaming(null);
          }}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "Enter") (e.target as HTMLInputElement).blur();
            if (e.key === "Escape") setRenaming(null);
          }}
        />
      ) : (
        <div className="mx-name" title={`${vca.name}: double-click to rename, right-click for the menu`} onDoubleClick={() => setRenaming(vca.name)} onContextMenu={(e) => {
          e.preventDefault();
          openContextMenu(e.clientX, e.clientY, [
            { label: "Rename", keys: "dbl-click", run: () => setRenaming(vca.name) },
            { label: "Mute", checked: vca.mute, run: () => void run({ type: "set_vca_mute", vca: vca.id, mute: !vca.mute }) },
            SEPARATOR,
            { label: "Delete VCA", danger: true, run: () => void run({ type: "remove_vca", vca: vca.id }) },
          ]);
        }}>
          {vca.name}
        </div>
      )}
      <button className={`mx-head-btn mx-vca-spill${spilled ? " is-on" : ""}`} aria-pressed={!!spilled} disabled={!members.length} title={!members.length ? `Spill shows only a VCA's tracks: ${vca.name} has none yet` : spilled ? "Show every track again" : `Spill: show only ${vca.name}'s tracks`} onClick={onSpill}>
        {spilled ? "All" : "Spill"}
      </button>
      <div className="mx-vca-members" title={members.map((m) => m.name).join(", ") || undefined}>
        {members.length ? members.map((m) => (
          <span key={m.id} className="mx-vca-member" style={{ borderColor: m.color }}>
            {m.name}
          </span>
        )) : <span className="muted">No tracks yet. Put one here with VCA at the top of its strip.</span>}
      </div>
      {selected && selected.kind !== "return" && (
        <button
          className="mx-head-btn mx-vca-assign"
          title={selected.vca === vca.id ? `Take ${selected.name} off this VCA` : `Put ${selected.name} on this VCA`}
          onClick={() => void run({ type: "set_track_vca", track: selected.id, vca: selected.vca === vca.id ? null : vca.id })}
        >
          {selected.vca === vca.id ? "−" : "+"} {selected.name}
        </button>
      )}
      <div className="mx-buttons">
        <Toggle on={vca.mute} label="M" color="var(--mute)" title="Mute every track on this VCA" onChange={(mute) => void run({ type: "set_vca_mute", vca: vca.id, mute })} />
      </div>
      <div className="mx-fader" style={{ marginBottom: underFader }}>
        <Fader value={vca.volume_db} height={faderHeight} label={vca.name} onCommit={(volume_db) => void run({ type: "set_vca_volume", vca: vca.id, volume_db })} />
      </div>
    </div>
  );
}
