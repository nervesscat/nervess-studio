import { useEffect } from "react";
import { formatCombo } from "../shortcuts";
import { useStudio } from "../store";
import { applyWorkspace, installWorkspaces } from "./workspaceController";
import { WORKSPACES } from "./workspaces";
import "./workspaces.css";

const KEYS = ["Ctrl+Alt+1", "Ctrl+Alt+2", "Ctrl+Alt+3", "Ctrl+Alt+4"];

/**
 * Arrange · Edit · Mix · Sound, at the right end of the status bar: the workspace switcher.
 * Each keeps its own layout, per project.
 */
export function WorkspaceSwitcher() {
  const active = useStudio((s) => s.ui.workspace);
  useEffect(() => installWorkspaces(), []);
  return (
    <div className="ws-switch" role="radiogroup" aria-label="Workspace">
      {WORKSPACES.map((w, i) => (
        <button
          key={w.id}
          type="button"
          role="radio"
          aria-checked={active === w.id}
          className={`ws-btn${active === w.id ? " is-on" : ""}`}
          title={`${w.label}: ${w.hint} (${formatCombo(KEYS[i])}${active === w.id ? ", again to reset it" : ""})`}
          onClick={() => applyWorkspace(w.id)}
        >
          {w.short}
        </button>
      ))}
    </div>
  );
}
