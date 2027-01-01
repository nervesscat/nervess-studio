// Recent projects go by the song's name; two with the same one (a song saved again under another
// file name, say) also show what tells them apart.

interface Recent {
  name: string;
  path: string;
}

const parts = (path: string) => path.split(/[\\/]/).filter(Boolean);
const stem = (path: string) => (parts(path).pop() ?? "").replace(/\.nervess$/i, "");

/** The file of `r` when another of `all` has its name, with its folder when the files match too. */
export function twinHint(r: Recent, all: readonly Recent[]): string | undefined {
  const twins = all.filter((o) => o.path !== r.path && o.name === r.name);
  if (!twins.length) return undefined;
  const file = stem(r.path);
  return twins.some((o) => stem(o.path) === file) ? parts(r.path).slice(-2, -1).concat(file).join("/") : file;
}
