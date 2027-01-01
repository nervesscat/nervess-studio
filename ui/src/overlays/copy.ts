import { toast } from "./toasts";

/** Copies `text` and says so: a copy shows nothing by itself. `what` opens the message ("Path"). */
export function copyText(text: string, what: string): void {
  const copied = navigator.clipboard?.writeText(text) ?? Promise.reject(new Error("no clipboard"));
  copied.then(
    () => toast(`${what} copied`, "success"),
    () => toast(`Could not copy: ${text}`, "error"),
  );
}
