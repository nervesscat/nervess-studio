import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { AdjectiveResult, AdjectiveTarget, Id } from "../../api/types";
import { noteEvent } from "../../components";
import { MACROS, macroAmount, summarizeResult } from "./macros";
import "./macros.css";

/** Macros for the whole chain in view (a track's or the master's), plus a box to say it in words. */
export function ChainMacros({ track }: { track: Id | null }) {
  const [status, setStatus] = useState("");
  const [words, setWords] = useState("");
  const target: AdjectiveTarget = track === null ? { master: true } : { track };

  useEffect(() => {
    if (!status) return;
    const t = setTimeout(() => setStatus(""), 5000);
    return () => clearTimeout(t);
  }, [status]);

  const apply = (adjective: string, amount: number) =>
    api
      .adjective(target, adjective, amount)
      .then((r: AdjectiveResult) => {
        setStatus(summarizeResult(r));
        noteEvent("macro", { ...target, adjective, amount });
      })
      .catch((err: unknown) => setStatus(String(err).replace(/^Error: /, "")));

  return (
    <div className="rack-chain-macros" role="group" aria-label={track === null ? "Master macros" : "Track macros"}>
      {MACROS.map((m) => (
        <button
          key={m.id}
          className="rack-macro"
          title={`${m.short} the whole chain\nClick: a step · Shift: a nudge · Alt: the other way`}
          onClick={(e) => void apply(m.id, macroAmount(e))}
        >
          {m.short}
        </button>
      ))}
      <input
        className="rack-macro-words"
        placeholder="a bit warmer and wider…"
        aria-label="Change the sound in words"
        value={words}
        onChange={(e) => setWords(e.target.value)}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter" && words.trim()) {
            void apply(words.trim(), 1).then(() => setWords(""));
          }
          if (e.key === "Escape") setWords("");
        }}
      />
      {status && (
        <span className="rack-macro-status rack-chain-macro-status" title={status}>
          {status}
        </span>
      )}
    </div>
  );
}
