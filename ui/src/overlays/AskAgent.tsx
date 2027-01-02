import { useEffect, useRef, useState } from "react";
import { api } from "../api/client";
import { useDialogKeys } from "../components/DialogClose";
import { setAskDraft, useAskDraft } from "../lib/askDraft";
import { GLOBAL, useShortcuts } from "../shortcuts";
import { ASK_AGENT_KEYS, bindKeys } from "../shortcuts/keymap";
import { useStudio } from "../store";
import { errorText, toast } from "./toasts";
import "./overlays.css";

/**
 * "Ask the agent" (Ctrl+Shift+A, or from the palette): a request in words, posted to the agent
 * inbox (the Inbox panel above the action log), where an agent connected over MCP picks it up
 * (`inbox`, `inbox_done`). It carries the selected track, so "make this darker" has a "this".
 */
export function AskAgent() {
  const [open, setOpen] = useState(false);
  const { text } = useAskDraft();
  const [sending, setSending] = useState(false);
  const ref = useRef<HTMLTextAreaElement>(null);
  const before = useRef<HTMLElement | null>(null);
  useDialogKeys(ref, open);

  useShortcuts(
    GLOBAL,
    bindKeys(ASK_AGENT_KEYS, {
      "Ask the agent…": () => {
        before.current = document.activeElement as HTMLElement | null;
        setOpen((o) => !o);
      },
    }),
  );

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
      await api.inbox.post(t, useStudio.getState().selectedTrack ?? undefined);
      toast("Sent to the agent inbox", "success");
      setAskDraft({ text: "" });
      close();
    } catch (e) {
      toast(`Could not send: ${errorText(e)}`, "error");
    } finally {
      setSending(false);
    }
  };

  return (
    <div className="overlay ask-overlay" onPointerDown={close}>
      <div
        className="ask-sheet"
        role="dialog"
        aria-label="Ask the agent"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.preventDefault();
          e.stopPropagation();
          close();
        }}
      >
        <div className="ask-head">
          <span className="ask-title">Ask the agent</span>
          <span className="muted">Goes to the agent inbox; agents answer over MCP</span>
        </div>
        <textarea
          ref={ref}
          className="ask-input"
          rows={3}
          placeholder="e.g. Add a darker pad under the chorus and sidechain it to the kick"
          value={text}
          onChange={(e) => setAskDraft({ text: e.target.value })}
          onKeyDown={(e) => {
            if (e.key !== "Enter" || e.shiftKey) return;
            e.preventDefault();
            void send();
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
