import { useState } from "react";
import { GLOBAL, useShortcuts } from "../shortcuts";
import { bindKeys, CONNECT_AGENT_KEYS } from "../shortcuts/keymap";
import { claudeCodeCommand, clientConfig, mcpUrl, STDIO_COMMAND } from "./connect";
import { toast } from "./toasts";
import "./overlays.css";

/** Copies `text` and says so. */
function copy(text: string, what: string) {
  navigator.clipboard?.writeText(text).then(
    () => toast(`${what} copied`, "success"),
    () => toast(`Could not copy: select the text and copy it`, "error"),
  );
}

function Row({ label, value, what, block }: { label: string; value: string; what: string; block?: boolean }) {
  return (
    <div className="ca-row">
      <div className="ca-label">{label}</div>
      <div className="ca-value">
        {block ? <pre className="ca-code">{value}</pre> : <code className="ca-code">{value}</code>}
        <button className="ca-copy" onClick={() => copy(value, what)}>
          Copy
        </button>
      </div>
    </div>
  );
}

/**
 * Help → Connect an agent (Ctrl+Alt+A, or the palette): the studio's MCP endpoint and the config
 * an MCP client needs, each with a Copy button. The desktop shell shows its own native dialog.
 */
export function ConnectAgent() {
  const [open, setOpen] = useState(false);
  useShortcuts(GLOBAL, bindKeys(CONNECT_AGENT_KEYS, { "Connect an agent…": () => setOpen((o) => !o) }));
  if (!open) return null;
  const origin = location.origin;
  const close = () => setOpen(false);
  return (
    <div
      className="overlay ask-overlay"
      onPointerDown={close}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.stopPropagation();
        close();
      }}
    >
      <div className="ask-sheet ca-sheet" role="dialog" aria-label="Connect an agent" onPointerDown={(e) => e.stopPropagation()}>
        <div className="ask-head">
          <span className="ask-title">Connect an agent</span>
          <span className="muted">Agents compose, edit and mix this project over MCP</span>
          <span className="tabbar-fill" />
          <button className="icon-btn" title="Close (Esc)" aria-label="Close" autoFocus onClick={close}>
            ×
          </button>
        </div>
        <div className="ca-body">
          <Row label="MCP endpoint (streamable HTTP)" value={mcpUrl(origin)} what="Endpoint" />
          <Row label="Claude Code" value={claudeCodeCommand(origin)} what="Command" />
          <Row label="MCP client config (JSON)" value={clientConfig(origin)} what="Config" block />
          <Row label="Or over stdio (the client starts the studio)" value={STDIO_COMMAND} what="Command" />
          <p className="muted ca-note">
            What agents do shows in the Agent panel and the action log, each edit undoable. Requests you write in the agent inbox (Ctrl+Shift+A)
            reach them there.
          </p>
        </div>
      </div>
    </div>
  );
}
