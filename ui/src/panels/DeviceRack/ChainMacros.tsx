import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { AdjectiveResult, AdjectiveTarget, Id } from "../../api/types";
import { noteEvent } from "../../components";
import { deviceParams } from "../../lib/io";
import { errorText } from "../../overlays/toasts";
import { useStudio } from "../../store";
import { MACROS, formatAmount, macroAmount, summarizeResult } from "./macros";
import { useMacroDrag } from "./useMacroDrag";
import "./macros.css";

/** Macros for the whole chain in view (a track's or the master's), plus a box to say it in words. */
export function ChainMacros({ track }: { track: Id | null }) {
  const [status, setStatus] = useState("");
  const [failed, setFailed] = useState(false);
  const [words, setWords] = useState("");
  // A group's macros reach the tracks inside it as well as its own bus.
  const isGroup = useStudio((s) => (track === null ? false : s.project?.tracks.find((t) => t.id === track)?.kind === "group"));
  const target: AdjectiveTarget = track === null ? { master: true } : isGroup ? { track, children: true } : { track };

  useEffect(() => {
    if (!status) return;
    const t = setTimeout(() => setStatus(""), 5000);
    return () => clearTimeout(t);
  }, [status]);

  const apply = (adjective: string, amount: number, dryRun = false) =>
    api
      .adjective(target, adjective, amount, dryRun)
      .then((r: AdjectiveResult) => {
        setFailed(false);
        setStatus(dryRun ? `${formatAmount(amount)} (release to apply): ${summarizeResult(r, deviceParams)}` : summarizeResult(r, deviceParams));
        if (!dryRun) noteEvent("macro", { ...target, adjective, amount });
        return true;
      })
      .catch((err: unknown) => {
        setFailed(true);
        setStatus(errorText(err));
        return false;
      });
  const { drag, handlers } = useMacroDrag(
    (id, amount) => void apply(id, amount),
    (id, amount) => void apply(id, amount, true),
  );

  return (
    <div className="rack-chain-macros" role="group" aria-label={track === null ? "Master macros" : "Track macros"}>
      {MACROS.map((m) => {
        const h = handlers(m.id);
        const dragging = drag?.id === m.id;
        return (
          <button
            key={m.id}
            className={dragging ? "rack-macro is-dragging" : "rack-macro"}
            title={`${m.long}, on every device of the chain\nClick: a step · Shift: a nudge · Alt: the other way · Drag up/down: choose how much`}
            onPointerDown={h.onPointerDown}
            onPointerMove={h.onPointerMove}
            onPointerUp={h.onPointerUp}
            onPointerCancel={h.onPointerCancel}
            onClick={(e) => {
              const amount = macroAmount(e);
              h.click(() => void apply(m.id, amount));
            }}
          >
            {dragging ? formatAmount(drag.amount) : m.short}
          </button>
        );
      })}
      <input
        className="rack-macro-words"
        placeholder="a bit warmer and wider…"
        aria-label="Change the sound in words"
        value={words}
        onChange={(e) => setWords(e.target.value)}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter" && words.trim()) {
            // A word the studio does not know stays, to be changed.
            void apply(words.trim(), 1).then((ok) => ok && setWords(""));
          }
          if (e.key === "Escape") setWords("");
        }}
      />
      {status && (
        <span className={`rack-macro-status rack-chain-macro-status${failed ? " is-error" : ""}`} role="status" title={status}>
          {status}
        </span>
      )}
    </div>
  );
}
