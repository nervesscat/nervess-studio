import { useLayoutEffect, useRef, useState } from "react";
import { FormOverlay } from "../components";
import { OTHER, useAsk } from "./questions";
import "./overlays.css";
import { holdKeys } from "../shortcuts";

/** Shows the question `askText` or `askConfirm` put: Enter says yes, Escape no, as does a click outside before anything is typed. */
export function Ask() {
  const q = useAsk((s) => s.question);
  return q && <AskSheet key={q.title} q={q} />;
}

function AskSheet({ q }: { q: NonNullable<ReturnType<typeof useAsk.getState>["question"]> }) {
  const typed = q.value !== undefined;
  const [text, setText] = useState(q.value ?? "");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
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

  const submit = async () => {
    if (busy || (typed && !text.trim())) return;
    if (!q.attempt) return q.answer(text);
    setBusy(true);
    try {
      await q.attempt(text);
      q.answer(text);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setBusy(false);
      input.current?.focus();
      input.current?.select();
    }
  };

  return (
    <FormOverlay className="overlay ask-overlay ask-question" onClose={() => q.answer(null)}>
      <form
        className="ask-sheet ask-small"
        role="dialog"
        aria-label={q.title}
        data-testid="ask"
        onPointerDown={(e) => e.stopPropagation()}
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
        onKeyDown={(e) => {
          holdKeys(e);
          if (e.key !== "Escape") return;
          e.preventDefault();
          q.answer(null);
        }}
      >
        <div className="ask-body">
          <div className="ask-title">{q.title}</div>
          {q.hint && <div className="ask-hint">{q.hint}</div>}
          {typed && (
            <input
              ref={input}
              aria-label={q.title}
              aria-invalid={error !== null}
              value={text}
              onChange={(e) => {
                setText(e.target.value);
                setError(null);
              }}
            />
          )}
          {error && (
            <div className="ask-error" role="alert">
              {error}
            </div>
          )}
        </div>
        <div className="fd-foot">
          <button type="button" onClick={() => q.answer(null)}>
            Cancel
          </button>
          {q.other && (
            <button type="button" onClick={() => q.answer(OTHER)}>
              {q.other}
            </button>
          )}
          <button ref={yes} type="submit" className={q.danger ? "is-danger" : "on"} disabled={busy || (typed && !text.trim())}>
            {q.action}
          </button>
        </div>
      </form>
    </FormOverlay>
  );
}
