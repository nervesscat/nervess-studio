import { createContext, useContext, type MouseEvent, type PointerEvent, type ReactNode } from "react";
import type { Id, MappingTarget } from "../api/types";
import { describeCc, mappingFor, removeMapping, sameTarget, startLearn } from "../lib/io";
import { useStudio } from "../store";
import { openContextMenu, SEPARATOR } from "../overlays/ContextMenu/menu";
import "./widgets.css";

export interface LearnableProps {
  target: MappingTarget;
  children: ReactNode;
  /**
   * Alt-click arms MIDI learn too (knobs, faders, sliders). Off for buttons whose Alt-click
   * already means something (exclusive mute / solo); the context menu always offers it.
   */
  altClick?: boolean;
}

/**
 * Wraps a control for MIDI learn: right-click (or Alt-click) → "MIDI learn"; pulses while the
 * studio waits for a CC for it, and shows a dot once a controller drives it.
 */
export function Learnable({ target, children, altClick = true }: LearnableProps) {
  const available = useStudio((s) => s.ioAvailable === true);
  const learning = useStudio((s) => sameTarget(s.io?.learn, target));
  const mapping = useStudio((s) => mappingFor(s.project?.midi_mappings, target));
  if (!available && !mapping) return <>{children}</>;

  const menu = (e: MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    openContextMenu(e.clientX, e.clientY, [
      { label: mapping ? `MIDI: ${describeCc(mapping)}` : "MIDI", disabled: true },
      SEPARATOR,
      { label: learning ? "Cancel MIDI learn" : "MIDI learn", keys: altClick ? "Alt-click" : undefined, disabled: !available, run: () => startLearn(target) },
      ...(mapping ? [{ label: "Remove mapping", danger: true, run: () => removeMapping(mapping.id) }] : []),
    ]);
  };
  const down = (e: PointerEvent) => {
    if (!altClick || !e.altKey || e.button !== 0 || !available) return;
    e.preventDefault();
    e.stopPropagation();
    startLearn(target);
  };

  return (
    <span
      className={`w-learn${learning ? " is-learning" : ""}`}
      onContextMenu={menu}
      onPointerDownCapture={down}
      title={learning ? "MIDI learn: move a control on your controller (right-click to cancel)" : undefined}
    >
      {children}
      {mapping && <span className="w-learn-dot" title={`Mapped: ${describeCc(mapping)}`} />}
    </span>
  );
}

/** The device whose params the `ParamControl`s below belong to (the rack sets it per card). */
export const LearnDevice = createContext<Id | null>(null);

/** Makes a device param learnable when it sits inside a `LearnDevice`; else renders as is. */
export function LearnParam({ param, children, altClick }: { param: string; children: ReactNode; altClick?: boolean }) {
  const device = useContext(LearnDevice);
  if (device === null) return <>{children}</>;
  return (
    <Learnable target={{ type: "param", device, param }} altClick={altClick}>
      {children}
    </Learnable>
  );
}
