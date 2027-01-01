import { describe, expect, it } from "vitest";
import type { Project } from "../api/types";
import { placeIn, type SongPlace } from "./songPlace";
import { projectKey } from "./workspaces";

const song = (path: string | null, revision: number) => ({ tracks: [], clips: [], revision, file: { path, dirty: false } }) as unknown as Project;
const at = (path: string | null, revision: number): SongPlace => ({ key: projectKey(path), revision, selectedTrack: 1, selectedClip: null, selectedClips: [], scroll: { scrollX: 90, scrollY: 0 } });

describe("the place kept for a reload", () => {
  it("is of the song that was open, and of no other", () => {
    expect(placeIn(song("/a.nervess", 3), at("/a.nervess", 9))?.scroll.scrollX).toBe(90);
    expect(placeIn(song("/b.nervess", 3), at("/a.nervess", 3))).toBeNull();
    expect(placeIn(song("/a.nervess", 3), null)).toBeNull();
  });

  it("of an unsaved song is dropped once a new one has begun", () => {
    expect(placeIn(song(null, 7), at(null, 5))).not.toBeNull();
    expect(placeIn(song(null, 0), at(null, 5))).toBeNull();
  });
});
