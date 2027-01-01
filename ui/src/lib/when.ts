/** Times as the studio writes them: a 24-hour clock, and the day by name while it is near. */

const pad = (n: number) => String(n).padStart(2, "0");

/** "14:05", or "14:05:09" with seconds. */
export function clock(ms: number, seconds = false): string {
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}${seconds ? `:${pad(d.getSeconds())}` : ""}`;
}

/** Whole calendar days between two moments, in local time. */
function daysBetween(ms: number, now: number): number {
  const a = new Date(ms);
  const b = new Date(now);
  return Math.round((Date.UTC(b.getFullYear(), b.getMonth(), b.getDate()) - Date.UTC(a.getFullYear(), a.getMonth(), a.getDate())) / 86_400_000);
}

/** "Today 14:05", "Yesterday 23:10", "Dec 28, 14:05", or with the year when it is another one. */
export function when(ms: number, { seconds = false, now = Date.now() } = {}): string {
  const days = daysBetween(ms, now);
  const time = clock(ms, seconds);
  if (days <= 0) return `Today ${time}`;
  if (days === 1) return `Yesterday ${time}`;
  const d = new Date(ms);
  const sameYear = d.getFullYear() === new Date(now).getFullYear();
  return `${d.toLocaleDateString(undefined, { month: "short", day: "numeric", year: sameYear ? undefined : "numeric" })}, ${time}`;
}

/** The whole date and time, for tooltips. */
export function stamp(ms: number): string {
  return `${new Date(ms).toLocaleDateString(undefined, { dateStyle: "medium" })}, ${clock(ms, true)}`;
}
