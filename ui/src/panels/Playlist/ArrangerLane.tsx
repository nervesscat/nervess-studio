// The arranger lane under the ruler: one block per section (marker to marker). Drag a block to
// put the section somewhere else in the song (its clips and markers go with it), double-click to
// rename, right-click for duplicate, delete, loop and colour. Each edit is one command.

import { useMemo, useRef, useState } from "react";
import type { Command, Marker } from "../../api/types";
import { openContextMenu, SEPARATOR } from "../../overlays/ContextMenu";
import { useStudio } from "../../store";
import {
  ARRANGER_H,
  deleteCommand,
  duplicateCommand,
  insertCommands,
  moveCommand,
  nearestSlot,
  sections,
  slots,
  type Section,
} from "./arranger";
import { beatToX, xToBeat, type View } from "./geometry";
import { nextMarkerColor } from "./markers";
import { askText } from "../../overlays/questions";

interface Props {
  markers: readonly Marker[];
  songEnd: number;
  bar: number;
  view: View;
  width: number;
  run: (...c: Command[]) => Promise<unknown>;
  /** Scrolls a beat into view when it is not. */
  show: (beat: number) => void;
}

interface Drag {
  index: number;
  x0: number;
  grab: number;
  moved: boolean;
}

export function ArrangerLane({ markers, songEnd, bar, view, width, run, show }: Props) {
  const secs = useMemo(() => sections(markers, songEnd, bar), [markers, songEnd, bar]);
  const drag = useRef<Drag | null>(null);
  const [preview, setPreview] = useState<{ index: number; dx: number; slot: number } | null>(null);
  const laneRef = useRef<HTMLDivElement>(null);

  const localX = (e: { clientX: number }) => e.clientX - (laneRef.current?.getBoundingClientRect().left ?? 0);

  const onDown = (i: number) => (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    drag.current = { index: i, x0: e.clientX, grab: xToBeat(localX(e), view) - secs[i].start, moved: false };
  };
  const onMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    const dx = e.clientX - d.x0;
    if (!d.moved && Math.abs(dx) < 4) return;
    if (!secs[d.index].editable) return;
    d.moved = true;
    // The slot nearest to where the dragged block's start now is.
    const slot = nearestSlot(secs, xToBeat(localX(e), view) - d.grab);
    setPreview({ index: d.index, dx, slot });
  };
  const onUp = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    drag.current = null;
    const p = preview;
    setPreview(null);
    if (!d) return;
    if (!d.moved) {
      void useStudio.getState().seek(secs[d.index].start);
      return;
    }
    const cmd = p ? moveCommand(secs, d.index, p.slot) : null;
    if (cmd) void run(cmd);
    e.stopPropagation();
  };

  const rename = async (s: Section) => {
    const name = (await askText("Section name", s.marker.name, "Rename"))?.trim();
    if (name && name !== s.marker.name) void run({ type: "rename_marker", marker: s.marker.id, name });
  };

  const insert = async (s: Section, where: "before" | "after") => {
    const name = (await askText("New section name", "Section", "Insert"))?.trim();
    if (!name) return;
    await run(...insertCommands(s, where, name));
    show(where === "before" ? s.start : s.end);
  };

  const menu = (s: Section) => (e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    const dup = duplicateCommand(s);
    const del = deleteCommand(s);
    openContextMenu(e.clientX, e.clientY, [
      { label: `Duplicate “${s.marker.name}”`, disabled: !dup, run: () => dup && void run(dup).then(() => show(s.end)) },
      { label: "Insert empty section before", disabled: !s.editable, run: () => insert(s, "before") },
      { label: "Insert empty section after", disabled: !s.editable, run: () => insert(s, "after") },
      { label: "Rename…", run: () => rename(s) },
      { label: "Next colour", run: () => void run({ type: "set_marker_color", marker: s.marker.id, color: nextMarkerColor(s.marker.color) }) },
      {
        label: "Loop this section",
        disabled: !s.editable,
        run: () => void run({ type: "set_loop_region", region: [s.start, s.end] }),
      },
      SEPARATOR,
      { label: "Delete section and its time", danger: true, disabled: !del, run: () => del && void run(del) },
      { label: "Remove the marker only", run: () => void run({ type: "remove_marker", marker: s.marker.id }) },
    ]);
  };

  const slotX = preview ? beatToX(slots(secs)[preview.slot], view) : null;
  return (
    <div
      className="pl-arranger"
      ref={laneRef}
      style={{ width, height: ARRANGER_H }}
      data-testid="arranger-lane"
      onPointerMove={onMove}
      onPointerUp={onUp}
      onPointerCancel={() => {
        drag.current = null;
        setPreview(null);
      }}
      title="Sections: drag to reorder, double-click to rename, right-click to duplicate or delete"
    >
      {secs.length === 0 && <span className="pl-arranger-hint">Add markers on the ruler to make sections</span>}
      {secs.map((s, i) => {
        const x = beatToX(s.start, view);
        const w = Math.max(2, (s.end - s.start) * view.pxPerBeat - 1);
        if (x + w < 0 || x > width) return null;
        const dragging = preview?.index === i;
        return (
          <div
            key={s.marker.id}
            className={"pl-section" + (dragging ? " dragging" : "") + (s.editable ? "" : " empty")}
            data-section={s.marker.name}
            style={{
              left: x + (dragging ? preview.dx : 0),
              width: w,
              // Its name stays in sight while the section does.
              paddingLeft: x < 0 && !dragging ? 5 - x : undefined,
              background: s.marker.color || undefined,
            }}
            onPointerDown={onDown(i)}
            onDoubleClick={() => rename(s)}
            onContextMenu={menu(s)}
          >
            {s.marker.name}
          </div>
        );
      })}
      {slotX !== null && <div className="pl-section-slot" style={{ left: slotX - 1 }} />}
    </div>
  );
}
