// The toast queue: errors a command or request returned, plus short notices. Pure list
// operations (tested) and a tiny module store the <Toasts/> host renders.

export type ToastKind = "error" | "info" | "success";

export interface Toast {
  id: number;
  kind: ToastKind;
  text: string;
  /** The same message again while it shows bumps this instead of stacking a copy. */
  count: number;
  /** performance.now() when it was last raised; it fades `ttl` ms after. */
  at: number;
  ttl: number;
  /** A button that does what the message asks for. */
  action?: ToastAction;
}

export interface ToastAction {
  label: string;
  run: () => void;
}

export const MAX_TOASTS = 4;
export const TTL: Record<ToastKind, number> = { error: 7000, info: 3500, success: 3500 };

/** Adds a toast (or bumps the identical one showing), keeping the newest MAX_TOASTS. */
export function pushToast(list: readonly Toast[], kind: ToastKind, text: string, now: number, id: number, action?: ToastAction, ttl = TTL[kind]): Toast[] {
  const same = list.find((t) => t.kind === kind && t.text === text);
  if (same) return list.map((t) => (t === same ? { ...t, count: t.count + 1, at: now, action } : t));
  return [...list, { id, kind, text, count: 1, at: now, ttl, action }].slice(-MAX_TOASTS);
}

/** The toasts still showing at `now`; `hovered` ones never expire. */
export function expireToasts(list: readonly Toast[], now: number, hovered: number | null = null): Toast[] {
  const kept = list.filter((t) => t.id === hovered || now - t.at < t.ttl);
  return kept.length === list.length ? (list as Toast[]) : kept;
}

/** An error as one readable line ("HTTP 500" bodies, Error objects, strings). */
export function errorText(e: unknown): string {
  const s = e instanceof Error ? e.message : typeof e === "string" ? e : JSON.stringify(e);
  const line = (s ?? "").replace(/\s+/g, " ").trim();
  return line.length > 300 ? `${line.slice(0, 297)}…` : line || "Something went wrong";
}

let toasts: Toast[] = [];
let nextId = 1;
const listeners = new Set<() => void>();
const emit = () => listeners.forEach((l) => l());

/** `stays`: until it is clicked away, for what must not be missed. */
export function toast(text: string, kind: ToastKind = "info", action?: ToastAction, stays = false) {
  toasts = pushToast(toasts, kind, text, performance.now(), nextId++, action, stays ? Infinity : undefined);
  emit();
}

export function dismissToast(id: number) {
  toasts = toasts.filter((t) => t.id !== id);
  emit();
}

export function tickToasts(hovered: number | null) {
  const next = expireToasts(toasts, performance.now(), hovered);
  if (next !== toasts) {
    toasts = next;
    emit();
  }
}

export function getToasts(): readonly Toast[] {
  return toasts;
}

export function onToastsChange(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}
