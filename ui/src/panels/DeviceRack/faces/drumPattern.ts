// A drum machine's built-in sequencer patterns (`synth.drummachine` data `pattern.A`..`H`): the
// text the device reads, edited one step at a time. Lines are separated by newlines or `;`;
// `<pad>:<steps>` (or `p<pad>:`) programs a pad, one character a step (`.` rest, `x` hit, `X`
// accent, `f`/`F` flam, `1`..`9` a 10..90 % chance; spaces and `|` are ignored); `<pad>%:` lines
// hold probabilities and other lines settings (`length=`, `rate=`, `swing=`...). Edits keep every
// line they do not touch.

export const MAX_STEPS = 64;
const REST = /[.\-_]/;

/** The text's lines, empty ones dropped. */
const linesOf = (text: string) =>
  text
    .split(/[\n;]/)
    .map((l) => l.trim())
    .filter(Boolean);

/** The pad a step line programs (`3:` or `p3:`), else `null` (settings, probabilities, comments). */
function padOf(line: string): number | null {
  if (line.startsWith("#")) return null;
  const m = /^\s*p?(\d+)\s*:/i.exec(line);
  if (!m) return null;
  const n = Number(m[1]);
  return n >= 1 && n <= 16 ? n : null;
}

const stepChars = (line: string) => line.slice(line.indexOf(":") + 1).replace(/[\s|]/g, "");

/** The pad's steps as one character each (`""` when the pad has no line). */
export function padSteps(text: string, pad: number): string {
  const line = linesOf(text).find((l) => padOf(l) === pad);
  return line ? stepChars(line) : "";
}

/** The `length=` setting, else the longest pad line, else 16; at most 64. */
export function patternLength(text: string): number {
  let longest = 0;
  for (const l of linesOf(text)) {
    if (padOf(l) !== null) {
      longest = Math.max(longest, stepChars(l).length);
      continue;
    }
    if (/^\s*p?\d+\s*%\s*:/i.test(l) || l.startsWith("#")) continue;
    const m = /(?:^|\s)length=(\d+)/.exec(l);
    if (m) return Math.max(1, Math.min(MAX_STEPS, Number(m[1])));
  }
  return Math.min(MAX_STEPS, longest || 16);
}

/** A step's hit strength for drawing: 0 rest, 0.1..0.9 a chance, 1 hit, 2 accent. */
export function stepValue(c: string | undefined): number {
  if (!c || REST.test(c)) return 0;
  if (c === "X" || c === "F") return 2;
  if (/[1-9]/.test(c)) return Number(c) / 10;
  return 1;
}

/**
 * What a click writes: a rest becomes a hit, anything else a rest. With `accent` (Shift) a rest
 * or a plain hit becomes an accent.
 */
export function toggled(c: string | undefined, accent: boolean): string {
  const v = stepValue(c);
  if (accent && v < 2) return "X";
  return v > 0 ? "." : "x";
}

/** Steps grouped by four for reading: "x... x... x... x...". */
const grouped = (steps: string) => steps.replace(/(.{4})(?=.)/g, "$1 ");

/**
 * The text with one step of a pad set to `c`: the pad's line is padded with rests to `length`
 * (and written if it had none), every other line kept. Lines are joined with newlines.
 */
export function setStep(text: string, pad: number, step: number, c: string, length = patternLength(text)): string {
  const lines = linesOf(text);
  let steps = padSteps(text, pad).padEnd(Math.max(length, step + 1), ".").split("");
  steps[step] = c;
  steps = steps.slice(0, Math.max(length, steps.length));
  const line = `${pad}:${grouped(steps.join(""))}`;
  const at = lines.findIndex((l) => padOf(l) === pad);
  if (at >= 0) lines[at] = line;
  else {
    // After the last pad line below this pad, so pads stay in order.
    let after = -1;
    lines.forEach((l, i) => {
      const p = padOf(l);
      if (p !== null && p < pad) after = i;
    });
    lines.splice(after + 1, 0, line);
  }
  // A pad with nothing left on it drops its line.
  return lines.filter((l) => padOf(l) === null || /[^.\-_\s|]/.test(stepChars(l))).join("\n");
}

/** The text with `length=` set (on the first settings line, else a new first line). */
export function setLength(text: string, length: number): string {
  const n = Math.max(1, Math.min(MAX_STEPS, Math.round(length)));
  const lines = linesOf(text);
  const at = lines.findIndex((l) => padOf(l) === null && !l.startsWith("#") && !/^\s*p?\d+\s*%\s*:/i.test(l));
  if (at < 0) return [`length=${n}`, ...lines].join("\n");
  lines[at] = /(?:^|\s)length=\d+/.test(lines[at]) ? lines[at].replace(/length=\d+/, `length=${n}`) : `length=${n} ${lines[at]}`;
  return lines.join("\n");
}
