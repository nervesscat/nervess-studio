import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../api/client";
import type { InboxRequest } from "../../api/types";
import { Select } from "../../components";
import { Icon } from "../../components/Icon";
import { setAskDraft, useAskDraft } from "../../lib/askDraft";
import { useStudio } from "../../store";
import { ordered } from "./order";
import { newlyHandled, replyText } from "../../overlays/inboxReplies";
import { toast } from "../../overlays/toasts";
import "./inbox.css";
import { stamp } from "../../lib/when";

const POLL_MS = 3000;
const SHUT_KEY = "nervess.inbox.closed";

/** Whether the inbox was folded to its title (kept per browser). */
function loadClosed(): boolean {
  try {
    return globalThis.localStorage?.getItem(SHUT_KEY) === "1";
  } catch {
    return false;
  }
}

/** Requests to agents: the human posts them here, agents answer over MCP (`inbox`, `inbox_done`). */
export function Inbox() {
  const project = useStudio((s) => s.project);
  const setError = useStudio((s) => s.setError);
  const [list, setList] = useState<InboxRequest[]>([]);
  const { text, track } = useAskDraft();
  const [closed, setClosed] = useState(loadClosed);
  const toggle = () => {
    setClosed(!closed);
    try {
      globalThis.localStorage?.setItem(SHUT_KEY, closed ? "0" : "1");
    } catch {
      /* no storage */
    }
  };
  const inflight = useRef(false);
  const last = useRef<InboxRequest[] | null>(null);
  const lastKey = useRef("");

  const refresh = useRef(() => {});
  refresh.current = () => {
    if (inflight.current) return;
    inflight.current = true;
    api.inbox
      .list()
      .then((l) => {
        const next = Array.isArray(l) ? l : [];
        const key = JSON.stringify(next);
        // Same answer, same list: no re-render.
        if (key === lastKey.current) return;
        lastKey.current = key;
        // An agent answered: say so, wherever the human is looking.
        for (const r of newlyHandled(last.current, next)) toast(replyText(r), "success");
        last.current = next;
        setList(next);
      })
      .catch(() => {})
      .finally(() => {
        inflight.current = false;
      });
  };
  // Read once when it mounts or is opened (the count in the header needs it), and polled only while
  // it is open: a folded one does not keep asking.
  useEffect(() => {
    refresh.current();
    if (closed) return undefined;
    const t = setInterval(() => document.visibilityState !== "hidden" && refresh.current(), POLL_MS);
    return () => clearInterval(t);
  }, [closed]);

  const tracks = project?.tracks ?? [];
  const trackName = (id?: number) => tracks.find((t) => t.id === id)?.name;
  const rows = useMemo(() => ordered(list), [list]);
  const open = list.filter((r) => !r.handled).length;

  const sending = useRef(false);
  const send = () => {
    const t = text.trim();
    if (!t || sending.current) return;
    sending.current = true;
    api.inbox
      .post(t, tracks.some((x) => x.id === track) ? track : undefined)
      .then(() => {
        setAskDraft({ text: "" });
        refresh.current();
      })
      .catch((e: Error) => setError(e.message))
      .finally(() => (sending.current = false));
  };

  const field = useRef<HTMLTextAreaElement>(null);
  /** Takes a request back; its words return to the box, to be sent again put right. */
  const takeBack = (r: InboxRequest) =>
    void api.inbox
      .withdraw(r.id)
      .then(() => {
        setList((l) => l.filter((x) => x.id !== r.id));
        if (!text.trim()) {
          setAskDraft({ text: r.text, track: r.song === undefined ? (r.track ?? -1) : -1 });
          field.current?.focus();
        }
      })
      .catch((e: Error) => setError(e.message))
      .finally(() => refresh.current());

  return (
    <div className={`panel inbox${closed ? " is-closed" : ""}`}>
      <button
        type="button"
        className="panel-title inbox-title"
        aria-expanded={!closed}
        title={`${closed ? "Show" : "Hide"} the agent inbox`}
        onClick={toggle}
      >
        <span className="inbox-caret" aria-hidden>
          {closed ? "▸" : "▾"}
        </span>
        <span>Agent inbox</span>
        <span className={`inbox-count${open ? " is-open" : ""}`} title="Open requests">
          {open} open
        </span>
      </button>
      {!closed && (
        <>
          <div className="inbox-form">
            <textarea
              ref={field}
              className="inbox-text"
              rows={1}
              placeholder="Ask an agent… (Enter)"
              aria-label="Ask an agent"
              value={text}
              maxLength={2000}
              onChange={(e) => setAskDraft({ text: e.target.value })}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  send();
                }
                // Out of the field; the words stay until they are sent.
                if (e.key === "Escape") e.currentTarget.blur();
              }}
            />
            <Select
              value={track}
              title="The track it is about"
              options={[{ value: -1, label: "Any track" }, ...tracks.map((t) => ({ value: t.id, label: t.name }))]}
              onChange={(track) => setAskDraft({ track })}
            />
          </div>
          <div className="inbox-list">
            {rows.map((r) => (
              <div
                key={r.id}
                className={`inbox-row${r.handled ? " is-done" : ""}`}
                title={`#${r.id} · ${stamp(r.at_ms)}`}
              >
                {!r.handled && (
                  <button type="button" className="inbox-back" title="Take it back: the words return to the box" aria-label={`Take back request ${r.id}`} onClick={() => takeBack(r)}>
                    <Icon name="close" size={10} />
                  </button>
                )}
                <span className="inbox-meta">
                  #{r.id}
                  {r.song === undefined && r.track !== undefined && ` ${trackName(r.track) ?? `track ${r.track}`}`}
                </span>
                {r.song !== undefined && (
                  <span className="inbox-song" title={`Written while “${r.song}” was open`}>
                    in {r.song}
                  </span>
                )}
                {r.text}
                {r.handled && (
                  <span className="inbox-reply">
                    <b>{r.handled.by}</b> {r.handled.reply}
                  </span>
                )}
              </div>
            ))}
          </div>
        </>
      )}
    </div>
  );
}
