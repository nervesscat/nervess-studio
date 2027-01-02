import { useEffect, useRef } from "react";
import { Icon } from "./Icon";

export interface DialogCloseProps {
  onClose: () => void;
  title?: string;
  disabled?: boolean;
  autoFocus?: boolean;
}

const FOCUSABLE = "button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), a[href], [tabindex]:not([tabindex='-1'])";

/** Which way Tab has to be sent round: past the last control to the first, before the first to the last. */
export function wrapTab<T>(stops: readonly T[], at: T | null, back: boolean): T | null {
  if (!stops.length) return null;
  const i = at === null ? -1 : stops.indexOf(at);
  if (back) return i <= 0 ? stops[stops.length - 1] : null;
  return i === stops.length - 1 ? stops[0] : null;
}

/**
 * Keeps the keyboard in the dialog around `inside` (or in it) while it is open: a dialog with no field of its own
 * to start in takes the focus itself, Tab goes round in it, and the focus goes back when it closes.
 * Else Delete, Escape and the like would still go to the panel behind it.
 */
export function useDialogKeys(inside: React.RefObject<HTMLElement | null>, open = true) {
  useEffect(() => {
    const dialog = inside.current?.closest<HTMLElement>("[role=dialog]") ?? inside.current?.querySelector<HTMLElement>("[role=dialog]");
    if (!dialog) return;
    const before = document.activeElement as HTMLElement | null;
    // After the dialog's own effects: one that puts the focus in a field keeps it there.
    const t = requestAnimationFrame(() => {
      if (dialog.contains(document.activeElement)) return;
      if (!dialog.hasAttribute("tabindex")) dialog.tabIndex = -1;
      dialog.focus({ preventScroll: true });
    });
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Tab" || e.defaultPrevented || e.ctrlKey || e.altKey || e.metaKey) return;
      const stops = [...dialog.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => el.offsetParent !== null);
      const to = wrapTab(stops, document.activeElement as HTMLElement | null, e.shiftKey);
      if (!to) return;
      e.preventDefault();
      to.focus();
    };
    dialog.addEventListener("keydown", onKey);
    return () => {
      cancelAnimationFrame(t);
      dialog.removeEventListener("keydown", onKey);
      if (before?.isConnected && (document.activeElement === document.body || !document.activeElement)) before.focus({ preventScroll: true });
    };
  }, [inside, open]);
}

/** The button at the end of a dialog's head: the same icon, place and name in every dialog. */
export function DialogClose({ onClose, title = "Close (Esc)", disabled, autoFocus }: DialogCloseProps) {
  const ref = useRef<HTMLButtonElement>(null);
  useDialogKeys(ref);
  return (
    <button ref={ref} className="icon-btn dlg-close" title={title} aria-label="Close" disabled={disabled} autoFocus={autoFocus} onClick={onClose}>
      <Icon name="close" size={12} />
    </button>
  );
}
