import { useEffect, useRef, useState } from "react";
import { api } from "../api/client";
import { useShortcuts } from "../shortcuts";
import { useStudio } from "../store";
import { requestDetail } from "./askAgent";
import { errorText, toast } from "./toasts";
import "./overlays.css";

/**
 * "Ask the agent" (Ctrl+Shift+A, or from the palette): a request in words, logged as an
 * `agent_request` event in the action log, where an agent connected over MCP picks it up
 * (`read_actions`). It carries what is selected, so "make this darker" has a "this".
 */
export function AskAgent() {
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const ref = useRef<HTMLTextAreaElement>(null);
  const before = useRef<HTMLElement | null>(null);

  useShortcuts("global", [
    {
      keys: "Ctrl+Shift+A",
      label: "Ask the agent…",
      group: "Edit",
      inInputs: true,
      run: () => {
        before.current = document.activeElement as HTMLElement | null;
        setOpen((o) => !o);
      },
    },
  ]);

  useEffect(() => {
    if (open) requestAnimationFrame(() => ref.current?.focus());
    else if (before.current?.isConnected) before.current.focus({ preventScroll: true });
  }, [open]);

  if (!open) return null;
  const close = () => setOpen(false);
  const send = async () => {
    const t = text.trim();
    if (!t || sending) return;
    setSending(true);
    try {
      await api.event("agent_request", requestDetail(t, useStudio.getState()));
      toast("Sent to the agent: it is in the action log", "success");
      setText("");
      close();
    } catch (e) {
      toast(`Could not send: ${errorText(e)}`, "error");
    } finally {
      setSending(false);
    }
  };

  return (
    <div className="overlay ask-overlay" onPointerDown={close}>
      <div className="ask-sheet" role="dialog" aria-label="Ask the agent" onPointerDown={(e) => e.stopPropagation()}>
        <div className="ask-head">
          <span className="ask-title">Ask the agent</span>
          <span className="muted">Logged for any agent connected over MCP</span>
        </div>
        <textarea
          ref={ref}
          className="ask-input"
          rows={3}
          placeholder="e.g. Add a darker pad under the chorus and sidechain it to the kick"
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) void send();
            else if (e.key === "Escape") close();
            else return;
            e.preventDefault();
            e.stopPropagation();
          }}
        />
        <div className="ask-foot">
          <span className="muted">Enter sends · Shift+Enter new line · Esc closes</span>
          <button className="on" disabled={!text.trim() || sending} onClick={() => void send()}>
            {sending ? "Sending…" : "Send"}
          </button>
        </div>
      </div>
    </div>
  );
}
