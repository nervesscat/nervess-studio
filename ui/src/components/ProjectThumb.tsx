import type { ThumbRow } from "../api/types";

/** A project's arrangement in miniature: one row per track, its clips as bars in its colour. */
export function ProjectThumb({ rows, width = 96, height = 40 }: { rows: ThumbRow[]; width?: number; height?: number }) {
  const n = Math.max(rows.length, 1);
  const h = height / n;
  return (
    <svg className="project-thumb" width={width} height={height} viewBox={`0 0 ${width} ${height}`} aria-hidden>
      <rect width={width} height={height} fill="var(--bg-2, #111)" />
      {rows.map((r, i) =>
        r.clips.map(([a, b], j) => (
          <rect
            key={`${i}-${j}`}
            x={a * width}
            y={i * h + Math.min(1, h * 0.15)}
            width={Math.max(1, (b - a) * width - 0.5)}
            height={Math.max(1, h - Math.min(2, h * 0.3))}
            fill={r.color || "var(--accent)"}
            opacity={0.85}
          />
        )),
      )}
    </svg>
  );
}
