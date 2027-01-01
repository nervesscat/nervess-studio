/** A stored sound by the name it came with: without its folder, its ending and the code it is stored under. */
export const soundName = (path: string): string =>
  (path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? path).replace(/\.(wav|flac|aiff?|ogg|mp3)$/i, "").replace(/-[0-9a-f]{12,16}$/, "");
