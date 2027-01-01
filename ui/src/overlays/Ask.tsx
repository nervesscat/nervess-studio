import { useLayoutEffect, useRef, useState } from "react";
import { useAsk } from "./questions";
import "./overlays.css";

/** Shows the question `askText` or `askConfirm` put: Enter says yes, Escape or a click outside no. */
export function Ask() {
  const q = useAsk((s) => s.question);
  return q && <AskSheet key={q.title} q={q} />;
}

function AskSheet({ q }: { q: NonNullable<ReturnType<typeof useAsk.getState>["question"]> }) {
  const typed = q.value !== undefined;
  const [text, setText] = useState(q.value ?? "");
  const input = useRef<HTMLInputElement>(null);
  const yes = useRef<HTMLButtonElement>(null);

  // Focus goes in, and back to where it was, so the panel's keys work again after the answer.
  useLayoutEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    (input.current ?? yes.current)?.focus();
    input.current?.select();
    return () => {
      if (before?.isConnected) before.focus({ preventScroll: true });
    };
  }, []);

  return (
    <div className="overlay ask-overlay ask-question" onPointerDown={() => q.answer(null)}>
      <form
        className="ask-sheet ask-small"
        role="dialog"
        aria-label={q.title}
        data-testid="ask"
        onPointerDown={(e) => e.stopPropagation()}
        onSubmit={(e) => {
          e.preventDefault();
          if (!typed || text.trim()) q.answer(text);
        }}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key !== "Escape") return;
          e.preventDefault();
          q.answer(null);
        }}
      >
        <div className="ask-body">
          <div className="ask-title">{q.title}</div>
          {q.hint && <div className="ask-hint">{q.hint}</div>}
          {typed && <input ref={input} aria-label={q.title} value={text} onChange={(e) => setText(e.target.value)} />}
        </div>
        <div className="fd-foot">
          <button type="button" onClick={() => q.answer(null)}>
            Cancel
          </button>
          <button ref={yes} type="submit" className={q.danger ? "is-danger" : "on"} disabled={typed && !text.trim()}>
            {q.action}
          </button>
        </div>
      </form>
    </div>
  );
}
