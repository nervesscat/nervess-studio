import type { ReactNode } from "react";

interface Props {
  side: "left" | "right";
  open: boolean;
  width: number;
  label: string;
  keys: string;
  scope: string;
  onToggle: () => void;
  children: ReactNode;
}

/** A collapsible side pane; collapsed it is a thin rail with its name, click to reopen. */
export function SidePane({ side, open, width, label, keys, scope, onToggle, children }: Props) {
  if (!open) {
    return (
      <button className={`side-rail side-rail-${side}`} title={`Show ${label.toLowerCase()} (${keys})`} onClick={onToggle}>
        <span>{label}</span>
      </button>
    );
  }
  return (
    <aside className={`side-pane side-pane-${side}`} style={{ width }} data-scope={scope} tabIndex={-1}>
      <button className="pane-close icon-btn" title={`Hide ${label.toLowerCase()} (${keys})`} onClick={onToggle}>
        {side === "left" ? "‹" : "›"}
      </button>
      {children}
    </aside>
  );
}
