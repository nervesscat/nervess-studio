// The piano roll's tools: their keys, toolbar icons and grid cursors.

export type Tool = "draw" | "paint" | "select" | "slice" | "glue" | "mute";

export interface ToolInfo {
  tool: Tool;
  /** Its shortcut in the piano roll. */
  key: string;
  icon: string;
  title: string;
  /** The grid's cursor while it is picked (over notes too, for the tools that act on them). */
  cursor: string;
}

/** A cursor drawn in SVG (white on a black outline), with a plain fallback. */
const glyph = (path: string, hx: number, hy: number, fallback: string) =>
  `url("data:image/svg+xml,${encodeURIComponent(
    `<svg xmlns='http://www.w3.org/2000/svg' width='20' height='20' viewBox='0 0 20 20' fill='none' stroke-width='1.6' stroke-linecap='round'><g stroke='black' stroke-width='3.4'>${path}</g><g stroke='white'>${path}</g></svg>`,
  )}") ${hx} ${hy}, ${fallback}`;

const SCISSORS = glyph("<circle cx='5' cy='15' r='2.5'/><circle cx='12' cy='15' r='2.5'/><path d='M6.5 13 L14 2 M10.5 13 L3 2'/>", 9, 2, "col-resize");
const GLUE = glyph("<path d='M3 10 H8 M12 10 H17 M8 6 V14 M12 6 V14'/>", 10, 10, "copy");
const MUTE = glyph("<rect x='3' y='7' width='14' height='6' rx='1'/><path d='M3 17 L17 3'/>", 10, 10, "not-allowed");
const BRUSH = glyph("<path d='M3 17 Q5 12 8 12 L16 3 L17 4 L9 13 Q8 16 3 17 Z'/>", 3, 17, "cell");

export const TOOLS: readonly ToolInfo[] = [
  { tool: "draw", key: "B", icon: "✎", title: "Draw (B): click to add, drag to set length", cursor: "crosshair" },
  { tool: "paint", key: "P", icon: "▦", title: "Paint (P): drag to stamp notes of the last length along the grid", cursor: BRUSH },
  { tool: "select", key: "V", icon: "⬚", title: "Select (V): click or drag a marquee", cursor: "default" },
  { tool: "slice", key: "C", icon: "✂", title: "Slice (C): click a note to cut it at the beat, or drag a line across notes", cursor: SCISSORS },
  { tool: "glue", key: "U", icon: "⊕", title: "Glue (U): click a note to join it with the next one, or drag over notes", cursor: GLUE },
  { tool: "mute", key: "T", icon: "◌", title: "Mute (T): click or drag over notes to mute / unmute them", cursor: MUTE },
];

/** The tools whose clicks act on notes rather than move them. */
export const actsOnNotes = (t: Tool): boolean => t === "slice" || t === "glue" || t === "mute";

export const cursorOf = (t: Tool): string => TOOLS.find((i) => i.tool === t)?.cursor ?? "default";

const ON_EMPTY: Record<Tool, string> = {
  draw: "Click: add · Shift-drag: select · Shift+right-click: menu",
  paint: "Drag: add notes along the grid · Shift-drag: select · Shift+right-click: menu",
  select: "Drag: select · Double-click: add · Shift+right-click: menu",
  slice: "Click a note: cut it there · Drag: cut across notes",
  glue: "Click a note: join it with the next one · Drag: join the notes you pass",
  mute: "Click a note, or drag over notes: mute or unmute",
};

/** What the mouse does where it is on the roll, for the status bar. */
export function rollHint(region: string, tool: Tool, onNote: boolean): string {
  if (region === "ruler") return "Click: set the cursor for paste · Orange marker: the clip's length";
  if (region === "velocity") return "Drag a bar: velocity · Right-drag: draw a ramp";
  if (region === "keys") return "Press: play the note";
  return onNote && !actsOnNotes(tool) ? "Drag: move · End: length · Ctrl-drag: copy · Right-click: delete (Shift: menu)" : ON_EMPTY[tool];
}
