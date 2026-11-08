// The studio's icons: one 16-unit grid, 1.5-unit strokes, filled shapes for transport, all in
// `currentColor`, so a button's colour (hover, on, disabled) is the icon's. Unicode glyphs
// (▶ ⏮ ⟲ ↶) render in a different font, size and even as emoji from one OS to the next.

import type { ReactElement } from "react";

const S = { fill: "none", stroke: "currentColor", strokeWidth: 1.5, strokeLinecap: "round", strokeLinejoin: "round" } as const;
const F = { fill: "currentColor", stroke: "none" } as const;

export const ICONS = {
  play: <path {...F} d="M4.5 2.8v10.4a.6.6 0 0 0 .9.5l8.2-5.2a.6.6 0 0 0 0-1L5.4 2.3a.6.6 0 0 0-.9.5z" />,
  pause: (
    <g {...F}>
      <rect x="3.5" y="3" width="3" height="10" rx=".6" />
      <rect x="9.5" y="3" width="3" height="10" rx=".6" />
    </g>
  ),
  stop: <rect {...F} x="3.5" y="3.5" width="9" height="9" rx="1" />,
  record: <circle {...F} cx="8" cy="8" r="4.75" />,
  toStart: (
    <g {...F}>
      <rect x="2.5" y="3" width="2" height="10" rx=".5" />
      <path d="M13.5 3.3v9.4a.5.5 0 0 1-.8.4L6.2 8.4a.5.5 0 0 1 0-.8l6.5-4.7a.5.5 0 0 1 .8.4z" />
    </g>
  ),
  loop: (
    <g {...S}>
      <path d="M3 9V7.5A3.5 3.5 0 0 1 6.5 4H12" />
      <path d="M10 2l2 2-2 2" />
      <path d="M13 7v1.5A3.5 3.5 0 0 1 9.5 12H4" />
      <path d="M6 14l-2-2 2-2" />
    </g>
  ),
  undo: (
    <g {...S}>
      <path d="M5.5 3.5L2.5 6.5l3 3" />
      <path d="M2.5 6.5h7a3.5 3.5 0 0 1 0 7H7" />
    </g>
  ),
  redo: (
    <g {...S}>
      <path d="M10.5 3.5l3 3-3 3" />
      <path d="M13.5 6.5h-7a3.5 3.5 0 0 0 0 7H9" />
    </g>
  ),
  metronome: (
    <g {...S}>
      <path d="M6 2.5h4l2.5 11h-9z" />
      <path d="M8 10.5l3.5-6" />
    </g>
  ),
  help: (
    <g {...S}>
      <circle cx="8" cy="8" r="6" />
      <path d="M6.3 6.3a1.8 1.8 0 1 1 2.5 1.6c-.5.2-.8.6-.8 1.1v.4" />
      <circle {...F} cx="8" cy="11.6" r=".8" />
    </g>
  ),
  plus: <path {...S} d="M8 3.5v9M3.5 8h9" />,
  minus: <path {...S} d="M3.5 8h9" />,
  fit: <path {...S} d="M2.5 6V3.5a1 1 0 0 1 1-1H6M10 2.5h2.5a1 1 0 0 1 1 1V6M13.5 10v2.5a1 1 0 0 1-1 1H10M6 13.5H3.5a1 1 0 0 1-1-1V10" />,
  close: <path {...S} d="M4 4l8 8M12 4l-8 8" />,
  download: <path {...S} d="M8 2.5v7.5M5 7l3 3 3-3M3 12.5h10" />,
  chevronDown: <path {...S} d="M4.5 6.5L8 10l3.5-3.5" />,
  chevronLeft: <path {...S} d="M9.5 4.5L6 8l3.5 3.5" />,
  chevronRight: <path {...S} d="M6.5 4.5L10 8l-3.5 3.5" />,
  arrowLeft: <path {...S} d="M12.5 8h-9M6.5 5L3.5 8l3 3" />,
  arrowRight: <path {...S} d="M3.5 8h9M9.5 5l3 3-3 3" />,
  copy: (
    <g {...S}>
      <rect x="5.5" y="5.5" width="7.5" height="7.5" rx="1" />
      <path d="M10.5 3.5v-.5a.5.5 0 0 0-.5-.5H3.5a.5.5 0 0 0-.5.5V10a.5.5 0 0 0 .5.5H4" />
    </g>
  ),
  reset: (
    <g {...S}>
      <path d="M3.2 8a4.8 4.8 0 1 0 1.4-3.4" />
      <path d="M3 2.5v2.8h2.8" />
    </g>
  ),
  dice: (
    <g {...S}>
      <rect x="2.5" y="2.5" width="11" height="11" rx="2" />
      <circle {...F} cx="5.6" cy="5.6" r=".9" />
      <circle {...F} cx="8" cy="8" r=".9" />
      <circle {...F} cx="10.4" cy="10.4" r=".9" />
    </g>
  ),
  paste: (
    <g {...S}>
      <rect x="3.5" y="3.5" width="9" height="10" rx="1" />
      <path d="M6 3.5V2.5h4v1M6 7.5h4M6 10h4" />
    </g>
  ),
  window: (
    <g {...S}>
      <rect x="2.5" y="3" width="11" height="10" rx="1" />
      <path d="M2.5 6h11" />
    </g>
  ),
} satisfies Record<string, ReactElement>;

export type IconName = keyof typeof ICONS;

/** An icon at `size` px (default 14), hidden from screen readers: the button names itself. */
export function Icon({ name, size = 14, className }: { name: IconName; size?: number; className?: string }) {
  return (
    <svg className={`icon${className ? ` ${className}` : ""}`} width={size} height={size} viewBox="0 0 16 16" aria-hidden focusable="false">
      {ICONS[name]}
    </svg>
  );
}
