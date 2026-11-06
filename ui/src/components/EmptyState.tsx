import type { ReactNode } from "react";
import "./emptystate.css";

export interface EmptyStateProps {
  /** One line: what is (not) here. */
  title: string;
  /** What to do about it. */
  hint?: ReactNode;
  /** Buttons that do it. */
  actions?: ReactNode;
  /** Waiting on the studio: a spinner instead of the glyph. */
  loading?: boolean;
  /** A single character drawn large above the title (♪, ⧉, ▤). */
  glyph?: string;
}

/**
 * What a panel shows when it has nothing to show, or is still waiting: centred in the panel,
 * the same look everywhere. For a short line inside a list, `.muted` text is enough.
 */
export function EmptyState({ title, hint, actions, loading, glyph }: EmptyStateProps) {
  return (
    <div className="empty-state" role={loading ? "status" : undefined} aria-busy={loading || undefined}>
      {loading ? <span className="empty-spinner" aria-hidden /> : glyph && <span className="empty-glyph" aria-hidden>{glyph}</span>}
      <div className="empty-title">{title}</div>
      {hint && <div className="empty-hint">{hint}</div>}
      {actions && <div className="empty-actions">{actions}</div>}
    </div>
  );
}

/** The one loading state every panel shows before the studio answers. */
export const Connecting = () => <EmptyState loading title="Connecting to the studio…" />;
