import { describe, expect, it } from "vitest";
import type { ActionEntry, Project } from "../api/types";
import { openedBy, replacedText } from "./songReplaced";

const ev = (what: string, kind: "agent" | "human", name: string) => ({ action: "event", what, actor: { kind, name } }) as unknown as ActionEntry;
const song = (name: string, dirty: boolean, tracks = 1) => ({ name, tracks: Array(tracks).fill({}), file: { path: null, dirty } }) as unknown as Project;

describe("a song put in the place of the open one", () => {
  it("is told with who did it and what became of the changes", () => {
    const log = [ev("project_loaded", "human", "human"), ev("project_loaded", "agent", "claude"), ev("play", "human", "human")];
    expect(openedBy(log)).toBe("claude");
    expect(openedBy(log.slice(0, 1))).toBe("Another window");
    expect(replacedText("claude", song("Mine", true), song("Untitled", false, 0))).toBe("claude started a new song. Your unsaved changes to “Mine” are kept.");
    expect(replacedText("claude", song("Mine", false), song("Neon", false))).toBe("claude opened “Neon”.");
  });
  it("says nothing when the studio started with it", () => {
    expect(openedBy([ev("project_loaded", "agent", "claude"), ev("session_start", "human", "human")])).toBeNull();
    expect(openedBy([])).toBeNull();
  });
});
