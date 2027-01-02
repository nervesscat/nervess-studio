import { describe, expect, it, vi } from "vitest";
import { isItem, type MenuItem } from "../ContextMenu/menu";
import { buildMenus, type MenuActions } from "../../layout/menubar/model";
import { hasSeenWelcome, markWelcomeSeen, onShowWelcome, resetWelcome, showWelcome, WELCOME_KEY } from "./seen";
import { cardPosition, clipToShow, spotlight, stepTo, TOUR_STEPS } from "./tour";

const memory = () => {
  const m = new Map<string, string>();
  return {
    getItem: (k: string) => m.get(k) ?? null,
    setItem: (k: string, v: string) => void m.set(k, v),
    removeItem: (k: string) => void m.delete(k),
    m,
  };
};

describe("welcome seen flag", () => {
  it("is unseen until dismissed, then remembered", () => {
    const s = memory();
    resetWelcome(s);
    expect(hasSeenWelcome(s)).toBe(false);
    markWelcomeSeen(s);
    expect(s.m.get(WELCOME_KEY)).toBe("1");
    expect(hasSeenWelcome(s)).toBe(true);
    resetWelcome(s);
    expect(hasSeenWelcome(s)).toBe(false);
  });

  it("survives storage that throws, for this page", () => {
    const broken = {
      getItem: () => {
        throw new Error("blocked");
      },
      setItem: () => {
        throw new Error("blocked");
      },
      removeItem: () => {
        throw new Error("blocked");
      },
    };
    resetWelcome(broken);
    expect(hasSeenWelcome(broken)).toBe(false);
    markWelcomeSeen(broken);
    expect(hasSeenWelcome(broken)).toBe(true);
    resetWelcome(broken);
  });

  it("tells listeners when asked to show again", () => {
    let n = 0;
    const off = onShowWelcome(() => n++);
    showWelcome();
    off();
    showWelcome();
    expect(n).toBe(1);
  });
});

describe("tour", () => {
  it("opens the earliest clip with notes for the piano roll's stop", () => {
    const clip = (id: number, start: number, notes: number, type = "midi") => ({ id, track: id * 10, start, content: { type, notes: Array(notes).fill({}) } });
    const song = (...clips: unknown[]) => ({ clips }) as unknown as Parameters<typeof clipToShow>[0];
    expect(clipToShow(song(clip(1, 8, 3), clip(2, 0, 0), clip(3, 4, 2)))).toEqual({ selectedClip: 3, selectedClips: [3], selectedTrack: 30 });
    expect(clipToShow(song())).toBeNull();
  });
  it("visits transport, playlist, piano roll, mixer, browser and log by data-scope", () => {
    expect(TOUR_STEPS.map((s) => s.id)).toEqual(["transport", "playlist", "pianoroll", "mixer", "browser", "log"]);
    for (const s of TOUR_STEPS) expect(s.target).toBe(`[data-scope="${s.id}"]`);
  });

  it("steps forward, back, and ends after the last", () => {
    expect(stepTo(0, -1)).toBe(0);
    expect(stepTo(0, 1)).toBe(1);
    expect(stepTo(3, -1)).toBe(2);
    expect(stepTo(TOUR_STEPS.length - 1, 1)).toBeNull();
  });

  it("keeps the highlight and the card inside the window", () => {
    const view = { width: 800, height: 600 };
    expect(spotlight({ left: 0, top: 0, width: 800, height: 40 }, view)).toEqual({ left: 0, top: 0, width: 800, height: 44 });
    // Room below a top bar: the card goes under it.
    expect(cardPosition({ left: 0, top: 0, width: 800, height: 44 }, view).top).toBe(54);
    // A panel at the bottom: the card goes above.
    const low = cardPosition({ left: 700, top: 400, width: 100, height: 200 }, view);
    expect(low.top).toBe(400 - 10 - 150);
    expect(low.left).toBe(800 - 320 - 8);
    // A tall panel at a side: the card goes beside it, not over it.
    expect(cardPosition({ left: 0, top: 60, width: 230, height: 540 }, view).left).toBe(240);
    expect(cardPosition({ left: 560, top: 60, width: 240, height: 540 }, view).left).toBe(560 - 10 - 320);
    // The whole window: inside it.
    expect(cardPosition({ left: 0, top: 0, width: 800, height: 600 }, view).top).toBe(8);
  });
});

describe("Help menu", () => {
  it("offers the welcome again when the host passes showWelcome", () => {
    const state = {
      playing: false, loop: false, metronome: false, recording: false, browserOpen: true, logOpen: false,
      bottomOpen: true, bottomTab: "mixer", hasProject: true, hasTrack: false, dirty: false, recent: [],
    };
    const actions: MenuActions = {
      addTrack: vi.fn(), deleteTrack: vi.fn(), openDocs: vi.fn(), openRecent: vi.fn(),
      exportMidi: vi.fn(), exportDawProject: vi.fn(), exportScore: vi.fn(), saveTemplate: vi.fn(), unsavedWork: vi.fn(), previousVersions: vi.fn(), startPage: vi.fn(), rescanPlugins: vi.fn(),
      projectInfo: vi.fn(), saveCopy: vi.fn(), revert: vi.fn(), audioFiles: vi.fn(),
    };
    const help = (a: MenuActions) =>
      (buildMenus([], state, a).find((m) => m.id === "help")!.items.filter(isItem) as MenuItem[]).find(
        (i) => i.label === "Show welcome screen again",
      );
    expect(help(actions)).toBeUndefined();
    let n = 0;
    const off = onShowWelcome(() => n++);
    help({ ...actions, showWelcome })!.run!();
    off();
    expect(n).toBe(1);
  });
});
