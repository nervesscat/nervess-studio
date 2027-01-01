import { whenSettled } from "../lib/settled";
import { useEffect, useRef } from "react";
import { registerShortcuts, type Shortcut } from "./registry";

/**
 * Registers a panel's shortcuts for as long as it is mounted. The defs may close over fresh
 * state on every render: the registry always calls the latest ones.
 */
export function useShortcuts(scope: string, defs: Shortcut[]) {
  const latest = useRef(defs);
  latest.current = defs;
  const shape = defs.map((d) => [d.keys, d.label, d.inInputs, d.repeat, d.group].join("|")).join(";");
  useEffect(() => {
    const stable = latest.current.map((d, i) => ({
      ...d,
      run: (e: KeyboardEvent) => whenSettled(() => latest.current[i]?.run(e), e.repeat),
    }));
    return registerShortcuts(scope, stable);
  }, [scope, shape]);
}
