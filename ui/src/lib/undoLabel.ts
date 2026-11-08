// What undo and redo would do, for their buttons' tooltips: "Undo set track volume ×3".

/** `verb` and the step's label ("Set track volume" → "Undo set track volume"); `verb` alone without one. */
export function undoText(verb: "Undo" | "Redo", label?: string | null): string {
  if (!label) return verb;
  return `${verb} ${label.charAt(0).toLowerCase()}${label.slice(1)}`;
}
