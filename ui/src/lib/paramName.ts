// A parameter's name where it stands alone (the action log, a mapping, what a word changed).

import type { ParamInfo } from "../api/types";

/** The names a device uses more than once ("Gain" of every EQ band), by its parameter list. */
const repeated = new WeakMap<readonly ParamInfo[], ReadonlySet<string>>();
function repeats(params: readonly ParamInfo[]): ReadonlySet<string> {
  let out = repeated.get(params);
  if (!out) {
    const seen = new Set<string>();
    const twice = new Set<string>();
    for (const p of params) (seen.has(p.name) ? twice : seen).add(p.name);
    repeated.set(params, (out = twice));
  }
  return out;
}

/**
 * The name, with its group in front when it says too little without it: one the device has several
 * of ("Band 2 Gain"), or a letter or two off a front panel ("ENV R").
 */
export function paramName(p: ParamInfo, params: readonly ParamInfo[]): string {
  const unclear = p.name.length <= 2 || repeats(params).has(p.name);
  return unclear && p.group && p.group !== p.name ? `${p.group} ${p.name}` : p.name;
}
