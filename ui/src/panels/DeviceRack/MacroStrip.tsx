import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { AdjectiveInfo, Device, DeviceInfo } from "../../api/types";
import { noteEvent } from "../../components";
import { MACROS, describeChanges, formatAmount, macroAmount, macroTitle, soundWords } from "./macros";
import { useMacroDrag } from "./useMacroDrag";
import "./macros.css";

/** Semantic macros under a device: brighter, warmer, more space... each one undoable step. */
export function MacroStrip({ device, info }: { device: Device; info: DeviceInfo | undefined }) {
  const [adjectives, setAdjectives] = useState<AdjectiveInfo[]>([]);
  const [status, setStatus] = useState("");
  const paramsKey = JSON.stringify(device.params);

  useEffect(() => {
    let live = true;
    api
      .adjectives(device.id)
      .then((list) => live && setAdjectives(list))
      .catch(() => live && setAdjectives([]));
    return () => {
      live = false;
    };
  }, [device.id, device.kind, paramsKey]);

  useEffect(() => {
    if (!status) return;
    const t = setTimeout(() => setStatus(""), 4000);
    return () => clearTimeout(t);
  }, [status]);

  const label = (id: string) => adjectives.find((x) => x.id === id)?.label ?? id;
  const run = (id: string, amount: number, dryRun = false) =>
    api
      .adjective({ device: device.id }, id, amount, dryRun)
      .then((r) => {
        setStatus(`${label(id)} ${formatAmount(amount)}${dryRun ? " (release to apply)" : ""}: ${describeChanges(r.changes, info?.params)}`);
        if (!dryRun) noteEvent("macro", { device: device.id, kind: device.kind, adjective: id, amount });
      })
      .catch((err: unknown) => setStatus(String(err)));
  const { drag, handlers } = useMacroDrag(
    (id, amount) => void run(id, amount),
    (id, amount) => void run(id, amount, true),
  );

  if (!adjectives.length) return null;
  return (
    <div className="rack-macros" role="group" aria-label="Sound macros">
      {MACROS.map((m) => {
        const a = adjectives.find((x) => x.id === m.id);
        const available = a?.available !== false;
        const h = handlers(m.id);
        const dragging = drag?.id === m.id;
        return (
          <button
            key={m.id}
            className={dragging ? "rack-macro is-dragging" : "rack-macro"}
            disabled={!available}
            title={macroTitle(a, available)}
            onPointerDown={h.onPointerDown}
            onPointerMove={h.onPointerMove}
            onPointerUp={h.onPointerUp}
            onPointerCancel={h.onPointerCancel}
            onClick={(e) => {
              const amount = macroAmount(e);
              h.click(() => void run(m.id, amount));
            }}
          >
            {dragging ? formatAmount(drag.amount) : m.short}
            {a?.position !== undefined && available && <span className="rack-macro-pos" style={{ width: `${Math.round(a.position * 100)}%` }} />}
          </button>
        );
      })}
      {!status && soundWords(adjectives).length > 0 && (
        <span className="rack-macro-words-now" title="Where this device sits along the macros now">
          {soundWords(adjectives).join(" · ")}
        </span>
      )}
      {status && (
        <span className="rack-macro-status" title={status}>
          {status}
        </span>
      )}
    </div>
  );
}
