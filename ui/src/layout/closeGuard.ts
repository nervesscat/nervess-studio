import { api } from "../api/client";

/** Whether autosave is on, as last read or changed here; null until it is known. */
let autosaveOn: boolean | null = null;

/** Records the autosave setting, read at start or changed in the unsaved-work dialog. */
export function setAutosaveKnown(enabled: boolean): void {
  autosaveOn = enabled;
}

/** Reads the autosave setting from the server once, so the guard knows it. */
export function loadAutosaveKnown(): void {
  api.files.autosaveSettings().then((s) => setAutosaveKnown(s.enabled), () => {});
}

/** Whether closing or reloading should ask first: unsaved changes that no autosave will keep.
 *  With autosave on, the studio saves them on idle and on an interval, so there is nothing to ask. */
export function shouldWarnBeforeClose(dirty: boolean, autosave: boolean | null): boolean {
  return dirty && autosave === false;
}

/** Asks the browser to confirm closing the window while `shouldWarnBeforeClose` holds.
 *  Returns a function that removes the listener. */
export function installCloseGuard(isDirty: () => boolean): () => void {
  const onBeforeUnload = (e: BeforeUnloadEvent) => {
    if (!shouldWarnBeforeClose(isDirty(), autosaveOn)) return;
    e.preventDefault();
    e.returnValue = "";
  };
  window.addEventListener("beforeunload", onBeforeUnload);
  return () => window.removeEventListener("beforeunload", onBeforeUnload);
}
