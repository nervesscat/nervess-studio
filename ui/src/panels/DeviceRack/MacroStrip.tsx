import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { AdjectiveInfo, Device, DeviceInfo } from "../../api/types";
import { noteEvent } from "../../components";
import { MACROS, describeChanges, macroAmount, macroTitle } from "./macros";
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

  if (!adjectives.length) return null;
  return (
    <div className="rack-macros" role="group" aria-label="Sound macros">
      {MACROS.map((m) => {
        const a = adjectives.find((x) => x.id === m.id);
        const available = a?.available !== false;
        return (
          <button
            key={m.id}
            className="rack-macro"
            disabled={!available}
            title={macroTitle(a, available)}
            onClick={(e) => {
              const amount = macroAmount(e);
              api
                .adjective({ device: device.id }, m.id, amount)
                .then((r) => {
                  setStatus(`${a?.label ?? m.short}: ${describeChanges(r.changes, info?.params)}`);
                  noteEvent("macro", { device: device.id, kind: device.kind, adjective: m.id, amount });
                })
                .catch((err: unknown) => setStatus(String(err)));
            }}
          >
            {m.short}
          </button>
        );
      })}
      {status && (
        <span className="rack-macro-status" title={status}>
          {status}
        </span>
      )}
    </div>
  );
}
