// What went wrong, in words: the studio's messages carry the system's ("No such file or directory
// (os error 2)") and the browser's ("Failed to fetch"), which say nothing to a musician.

/** What to say when a request never reached the studio. */
export const OFFLINE = "The studio is not answering. Try again once it is connected.";

const basename = (path: string) => path.split(/[\\/]/).pop() || path;

/** With a capital, as every other message has; a name or path at the front ("fx.eq", "a/b") stays. */
const sentence = (s: string) => (/^[a-z][a-z'’-]*(?=[\s:,]|$)/.test(s) ? s[0].toUpperCase() + s.slice(1) : s);

/** A refused value's limits, which the studio writes as a program does ("outside 20..999", ">= 0"). */
const limits = (s: string) =>
  s
    .replace(/(\d)\.\.(\d)/g, "$1 to $2")
    .replace(/must be >= 0\b/, "must be 0 or more")
    .replace(/^(\w+ [\d.-]+) > ([\d.]+)$/, "$1 is over $2");

/** A server's error message in plain words; one it does not know keeps its words. */
export function plainError(message: string): string {
  const os = /^(?:(.*): )?[^:]*\(os error (\d+)\)$/s.exec(message.trim());
  if (os) {
    const what = os[1] ? `“${basename(os[1])}”` : "the file";
    switch (os[2]) {
      case "2":
      case "3": // Windows: path not found
        return `There is no ${os[1] ? `file or folder ${what}` : "such file"}.`;
      case "5": // Windows: access denied
      case "13":
        return `You have no permission to use ${what} here. Pick another folder.`;
      case "28":
        return `The disk is full: ${what} could not be written.`;
      case "30":
        return `${what} is on a drive that cannot be written to.`;
    }
  }
  const midi = /^(?:(.+): )?midi file: invalid midi: /.exec(message);
  if (midi) return `${midi[1] ? `“${midi[1]}”` : "The file"} is not a MIDI file the studio can read.`;
  // By its number, which nobody sees: an agent or another window removed it a moment ago.
  const refused = message.trim().replace(/^invalid: /, "");
  const gone = /^(?:clip \d+ has )?no ([a-z][a-z ]*?) \d+$/i.exec(refused);
  if (gone) return `That ${gone[1] === "VCA" ? "VCA" : gone[1].toLowerCase()} is not in the song any more.`;
  return sentence(refused === message.trim() ? message : limits(refused));
}

/** `fetch`, with a request that never arrived said in words (an aborted one stays an AbortError). */
export const request: typeof fetch = (input, init) =>
  globalThis.fetch(input, init).catch((e: unknown) => {
    throw e instanceof TypeError ? new Error(OFFLINE) : e;
  });
