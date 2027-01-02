// Whether a song that takes the place of the open one was opened in this window: one opened by an
// agent, or in another window, has to be told.

let opening = 0;

/** Runs a request that opens a song. Its reply and the new project arrive in either order. */
export async function openHere<T>(request: Promise<T>): Promise<T> {
  opening++;
  try {
    return await request;
  } finally {
    setTimeout(() => opening--, 2000);
  }
}

export const openingHere = (): boolean => opening > 0;
