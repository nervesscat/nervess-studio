import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { AdjectiveTarget, Id } from "../../api/types";
import { deviceParams } from "../../lib/io";
import { errorText } from "../../overlays/toasts";
import { useStudio } from "../../store";
import { noteEvent } from "../../components";
import { summarizeResult } from "../DeviceRack/macros";

/**
 * A strip's word box: "warmer", "a bit brighter and wider"... applied to every enabled device
 * on the track (or the master) as one undo step. Collapsed to a "≈" button until clicked.
 */
export function Words({ track, name }: { track: Id | null; name: string }) {
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const [status, setStatus] = useState("");

  useEffect(() => {
    if (!status) return;
    const t = setTimeout(() => setStatus(""), 5000);
    return () => clearTimeout(t);
  }, [status]);

  // A group's words reach the tracks inside it as well as its own bus.
  const isGroup = useStudio((s) => (track === null ? false : s.project?.tracks.find((t) => t.id === track)?.kind === "group"));
  const target: AdjectiveTarget = track === null ? { master: true } : isGroup ? { track, children: true } : { track };
  const apply = (phrase: string) =>
    api
      .adjective(target, phrase)
      .then((r) => {
        setStatus(summarizeResult(r, deviceParams));
        noteEvent("macro", { ...target, adjective: phrase, amount: 1 });
        setText("");
        setOpen(false);
      })
      // The words stay in the box, to be changed.
      .catch((err: unknown) => useStudio.getState().setError(errorText(err)));

  if (!open) {
    return (
      <button className="mx-words-btn" title={status || `Change ${name}'s sound in words: warmer, more space, a bit brighter…`} onClick={() => setOpen(true)}>
        {status ? "✓" : "≈"}
      </button>
    );
  }
  return (
    <input
      className="mx-words"
      autoFocus
      placeholder="warmer…"
      aria-label={`Change ${name}'s sound in words`}
      value={text}
      onChange={(e) => setText(e.target.value)}
      onBlur={() => !text && setOpen(false)}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter" && text.trim()) void apply(text.trim());
        if (e.key === "Escape") {
          setText("");
          setOpen(false);
        }
      }}
    />
  );
}
