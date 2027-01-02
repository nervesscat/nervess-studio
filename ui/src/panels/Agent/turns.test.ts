import { describe, expect, it } from "vitest";
import type { ActionEntry, Command } from "../../api/types";
import { namesIn, otherSong } from "../ActionLog/names";
import { itemLines, pendingTurn, review, turns, verdictDetail } from "./turns";

const ctx = { project: null, devices: [] };
let seq = 0;
let clock = 1_000;
const human = { kind: "human", name: "human" } as const;
const agent = (name = "claude") => ({ kind: "agent", name }) as const;
const cmd = (type: string) => ({ type, bpm: 120 }) as unknown as Command;

/** A log entry `dt` ms after the previous one (0: the same batch). */
function e(actor: ActionEntry["actor"], action: ActionEntry["action"], extra: Partial<ActionEntry> = {}, dt = 10): ActionEntry {
  clock += dt;
  return {
    seq: ++seq,
    at_ms: clock,
    actor,
    source: actor.kind === "agent" ? "mcp" : "ui",
    action,
    project: "p",
    tempo_bpm: 120,
    ...(action === "command" ? { command: cmd("set_tempo") } : {}),
    ...extra,
  };
}

const reset = () => {
  seq = 0;
  clock = 1_000;
};

describe("turns", () => {
  it("groups consecutive agent actions, newest first, and ignores human listening", () => {
    reset();
    const log = [
      e(human, "command"),
      e(agent(), "command"),
      e(agent(), "event", { what: "render" }),
      e(human, "event", { what: "play" }),
      e(agent(), "command", { command: cmd("add_track") }),
      e(human, "command"),
      e(agent(), "command"),
      e(agent("other"), "command"),
    ];
    const t = turns(log, ctx);
    expect(t.map((x) => [x.agent, x.items.length])).toEqual([
      ["other", 1],
      ["claude", 1],
      ["claude", 3],
    ]);
    // Newest first inside a turn, with the tool each step used.
    expect(t[2].items.map((i) => i.tool)).toEqual(["add_track", "render", "set_tempo"]);
    expect(t[2].items[1].applied).toBeNull();
    expect(t[2].edits).toBe(2);
    expect(t[2].applied).toBe(2);
  });

  it("lists what one step did to several clips as one line, the edits still counted", () => {
    reset();
    const move = (clip: number, joins: boolean) => e(agent(), "command", { command: { type: "move_clip", clip, start: 8, track: null } as never, joins });
    const [t] = turns([e(agent(), "command", { joins: false }), move(1, false), move(2, true), move(3, true)], ctx);
    const lines = itemLines(t, ctx);
    expect(lines.map((l) => l.entries.length)).toEqual([3, 1]);
    expect(lines[0].line).toBe("Moved 3 clips");
    expect(t.edits).toBe(4);
  });

  it("splits a turn after a long quiet spell and marks undone edits", () => {
    reset();
    const log = [e(agent(), "command"), e(agent(), "command", {}, 10 * 60_000), e(agent(), "undo")];
    const t = turns(log, ctx);
    expect(t).toHaveLength(2);
    expect(t[0].items.map((i) => i.applied)).toEqual([null, false]);
    expect(t[0].applied).toBe(0);
  });
});

describe("after the song is opened again", () => {
  it("does not call what the agent left in it undone", () => {
    reset();
    const log = [e(agent(), "command"), e(agent(), "command"), e(human, "command"), e(human, "event", { what: "project_loaded" }), e(human, "event", { what: "session_start" })];
    const t = turns(log, ctx);
    expect(t[0].applied).toBe(2);
    expect(review(log, t, 0).get(t[0].id)?.state).toBe("earlier");
    // What was undone before that stays undone.
    const gone = [e(agent("b"), "command"), e(human, "undo"), e(human, "event", { what: "session_start" })];
    const g = turns(gone, ctx);
    expect(review(gone, g, 0).get(g[0].id)?.state).toBe("undone");
  });
});

describe("review", () => {
  it("makes the newest agent run on top of the undo stack the proposal, counting batch steps", () => {
    reset();
    const log = [e(human, "command"), e(agent(), "command"), e(agent(), "command"), e(agent(), "command", {}, 0)];
    const t = turns(log, ctx);
    const r = review(log, t, 0);
    expect(r.get(t[0].id)).toMatchObject({ state: "pending", steps: 2, edits: 3 });
    expect(pendingTurn(t, r)).toBe(t[0]);
    expect(verdictDetail(t[0], r.get(t[0].id)!)).toMatchObject({ agent: "claude", steps: 2, edits: 3, first_seq: 2, last_seq: 4 });
  });

  it("blocks reject on an older turn once the human edited after it", () => {
    reset();
    const log = [e(agent(), "command"), e(human, "command"), e(agent(), "command")];
    const t = turns(log, ctx);
    const r = review(log, t, 0);
    expect(r.get(t[0].id)?.state).toBe("pending");
    expect(r.get(t[1].id)?.state).toBe("blocked");
    expect(r.get(t[1].id)?.reason).toMatch(/You edited after this turn/);
  });

  it("blocks an older agent turn under a newer one, and frees it once that one is undone", () => {
    reset();
    const log = [e(agent(), "command"), e(human, "redo"), e(agent("other"), "command")];
    const t = turns(log, ctx);
    expect(review(log, t, 0).get(t[1].id)?.reason).toMatch(/newer agent turn/);
    const after = [...log, e(human, "undo")];
    const t2 = turns(after, ctx);
    const r2 = review(after, t2, 0);
    expect(r2.get(t2[0].id)?.state).toBe("undone");
    expect(r2.get(t2[1].id)?.state).toBe("pending");
  });

  it("leaves accepted edits out of the proposal, and turns without edits alone", () => {
    reset();
    const log = [e(agent(), "command"), e(agent(), "command"), e(agent(), "event", { what: "render" })];
    const t = turns(log, ctx);
    expect(review(log, t, 2).get(t[0].id)?.state).toBe("accepted");
    expect(review(log, t, 1).get(t[0].id)).toMatchObject({ state: "pending", steps: 1 });
    reset();
    const quiet = [e(agent(), "event", { what: "render" })];
    const tq = turns(quiet, ctx);
    expect(review(quiet, tq, 0).get(tq[0].id)?.state).toBe("none");
    expect(pendingTurn(tq, review(quiet, tq, 0))).toBeUndefined();
  });
});

describe("turns made in another song", () => {
  it("know their song, and say so only when it is not the one open", () => {
    reset();
    const opened = (path: string | null) => e(human, "event", { what: "project_loaded", detail: { path } });
    const songs = (log: ActionEntry[]) => turns(log, ctx).map((x) => otherSong(namesIn(log), x.id));
    expect(songs([e(agent(), "command"), opened("/s/beat.nervess"), e(agent(), "command"), opened(null), e(agent(), "command"), opened("/s/neon.nervess"), e(agent(), "command")])).toEqual([
      null,
      "another song",
      "beat",
      null,
    ]);
    // One unsaved song is not the next one, unless its work was brought back.
    const two = [opened(null), e(agent(), "command"), opened(null)];
    expect(songs(two)).toEqual(["another song"]);
    expect(songs([...two, e(human, "event", { what: "unsaved_work_recovered" })])).toEqual([null]);
    // Work done before a song's first save is still that song's.
    expect(songs([opened(null), e(agent(), "command"), e(human, "event", { what: "project_saved", detail: { path: "/s/new.nervess" } })])).toEqual([null]);
  });
});
