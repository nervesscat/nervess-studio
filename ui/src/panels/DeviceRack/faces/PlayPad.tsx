import { useRef, type ButtonHTMLAttributes, type ReactNode } from "react";
import { api } from "../../../api/client";
import type { Id } from "../../../api/types";

/** Plays a drum's note on `track` while it is held, one note at a time. */
export function usePadPlay(track: Id | undefined) {
  const held = useRef<number | null>(null);
  return (note: number, on: boolean) => {
    if (track === undefined) return;
    const prev = held.current;
    if (!on && prev !== note) return;
    if (on && prev !== null) api.audition(track, prev, false).catch(() => {});
    held.current = on ? note : null;
    api.audition(track, note, on).catch(() => {});
  };
}

export interface PlayPadProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children"> {
  note: number;
  play: (note: number, on: boolean) => void;
  /** Called as it is pressed, before the sound. */
  onPress?: () => void;
  /** Delete on the pad: what is on it goes, not the device it is in. */
  onDelete?: () => void;
  children: ReactNode;
}

/** A button that sounds a drum for as long as it is held, with the mouse, Space or Enter. */
export function PlayPad({ note, play, onPress, onDelete, children, ...rest }: PlayPadProps) {
  const isKey = (e: React.KeyboardEvent) => e.key === " " || e.key === "Enter";
  return (
    <button
      type="button"
      {...rest}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        onPress?.();
        play(note, true);
      }}
      onPointerUp={() => play(note, false)}
      onPointerLeave={() => play(note, false)}
      onKeyDown={(e) => {
        if (onDelete && (e.key === "Delete" || e.key === "Backspace")) {
          e.preventDefault();
          e.stopPropagation();
          onDelete();
          return;
        }
        if (!isKey(e)) return;
        // Handled here so the global Space (play) never sees it.
        e.preventDefault();
        e.stopPropagation();
        if (e.repeat) return;
        onPress?.();
        play(note, true);
      }}
      onKeyUp={(e) => {
        if (!isKey(e)) return;
        e.preventDefault();
        e.stopPropagation();
        play(note, false);
      }}
    >
      {children}
    </button>
  );
}
