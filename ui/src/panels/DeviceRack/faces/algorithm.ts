// FM algorithms read from the labels a device gives its "Algorithm" choice, e.g.
// "3: (4 + 3>2)>1": `a>b` means a modulates b, `+` and `,` put operators side by side (and a
// group feeds, or is fed by, every member), parentheses group. What leaves the whole
// expression goes to the output: the carriers. A label without that notation ("12") has no
// diagram, only its number.

export interface Algorithm {
  /** Operator numbers, ascending. */
  ops: number[];
  /** `[from, to]`: operator `from` modulates operator `to`. */
  edges: [number, number][];
  carriers: number[];
}

interface Node {
  ops: Set<number>;
  /** Operators whose output leaves this node. */
  outs: Set<number>;
  /** Operators that receive what feeds this node. */
  ins: Set<number>;
}

/** Parses an algorithm label; `null` when it is not in the notation. */
export function parseAlgorithm(label: string): Algorithm | null {
  const src = label.replace(/^\s*\d+\s*:\s*/, "").replace(/\s+/g, "");
  if (!/[>+,]/.test(src) || !/^[\d>+,()]+$/.test(src)) return null;
  const edges: [number, number][] = [];
  let i = 0;

  const union = (a: Set<number>, b: Set<number>) => new Set([...a, ...b]);

  function list(): Node | null {
    let n = chain();
    while (n && (src[i] === "+" || src[i] === ",")) {
      i++;
      const m = chain();
      if (!m) return null;
      n = { ops: union(n.ops, m.ops), outs: union(n.outs, m.outs), ins: union(n.ins, m.ins) };
    }
    return n;
  }

  function chain(): Node | null {
    let n = term();
    while (n && src[i] === ">") {
      i++;
      const m = term();
      if (!m) return null;
      for (const from of n.outs) for (const to of m.ins) edges.push([from, to]);
      n = { ops: union(n.ops, m.ops), outs: m.outs, ins: n.ins };
    }
    return n;
  }

  function term(): Node | null {
    if (src[i] === "(") {
      i++;
      const n = list();
      if (!n || src[i] !== ")") return null;
      i++;
      return n;
    }
    const m = /^\d+/.exec(src.slice(i));
    if (!m) return null;
    i += m[0].length;
    const op = Number(m[0]);
    return { ops: new Set([op]), outs: new Set([op]), ins: new Set([op]) };
  }

  const root = list();
  if (!root || i !== src.length) return null;
  const asc = (s: Iterable<number>) => [...s].sort((a, b) => a - b);
  return { ops: asc(root.ops), edges, carriers: asc(root.outs) };
}

export interface PlacedOp {
  op: number;
  /** Row from the bottom: carriers are 0, their modulators 1, ... */
  row: number;
  /** Column position, 0-based (may be fractional when centred over its targets). */
  col: number;
  carrier: boolean;
}

/**
 * Places operators for a diagram: carriers on the bottom row in ascending order, each
 * modulator one row above the highest thing it modulates and centred over its targets.
 */
export function layoutAlgorithm(a: Algorithm): { ops: PlacedOp[]; rows: number; cols: number } {
  const targets = new Map<number, number[]>(a.ops.map((o) => [o, []]));
  for (const [from, to] of a.edges) targets.get(from)?.push(to);
  const row = new Map<number, number>();
  const rowOf = (op: number, seen: Set<number> = new Set()): number => {
    const known = row.get(op);
    if (known !== undefined) return known;
    if (seen.has(op)) return 0; // a loop in the label: stop rather than recurse forever
    seen.add(op);
    const ts = targets.get(op) ?? [];
    const r = ts.length ? 1 + Math.max(...ts.map((t) => rowOf(t, seen))) : 0;
    row.set(op, r);
    return r;
  };
  a.ops.forEach((o) => rowOf(o));

  const col = new Map<number, number>();
  const rows = Math.max(0, ...row.values()) + 1;
  // Bottom row first: carriers (and any stray op without targets) left to right.
  for (let r = 0; r < rows; r++) {
    const here = a.ops.filter((o) => row.get(o) === r);
    const wanted = here.map((o) => {
      const ts = (targets.get(o) ?? []).filter((t) => col.has(t));
      return { o, x: ts.length ? ts.reduce((s, t) => s + col.get(t)!, 0) / ts.length : -1 };
    });
    // Wished position order; ops with nothing placed to sit over go after, by number.
    wanted.sort((p, q) => Number(p.x < 0) - Number(q.x < 0) || p.x - q.x || p.o - q.o);
    let next = 0;
    for (const w of wanted) {
      const x = Math.max(next, w.x < 0 ? next : w.x);
      col.set(w.o, x);
      next = x + 1;
    }
  }
  const cols = Math.max(1, ...[...col.values()].map((c) => c + 1));
  return {
    ops: a.ops.map((op) => ({ op, row: row.get(op) ?? 0, col: col.get(op) ?? 0, carrier: a.carriers.includes(op) })),
    rows,
    cols,
  };
}
