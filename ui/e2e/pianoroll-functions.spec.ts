// The piano roll's Functions menu, one entry at a time on every note of the clip (nothing
// selected): what each does to the notes, and that one undo takes it back.

import type { APIRequestContext, Page } from "@playwright/test";
import type { Note, NoteSpec, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, lanesAt, project, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};
const sorted = (p: Project) => [...notesOf(p)].sort((a, b) => a.start - b.start || a.pitch - b.pitch);
const brief = (p: Project) => sorted(p).map((n) => `${n.pitch}@${n.start}+${n.length}`);
const n = (pitch: number, start: number, length = 1, velocity = 0.5): NoteSpec => ({ pitch, start, length, velocity });

async function setNotes(page: Page, request: APIRequestContext, notes: NoteSpec[]) {
  const clip = (await project(request)).clips[0].id;
  const r = await request.post("/api/commands", { data: { commands: [{ type: "set_notes", clip, notes }] } });
  expect(r.ok()).toBe(true);
  await expect(page.getByTestId("pianoroll-grid")).toHaveAttribute("data-note-count", String(notes.length));
}

test("piano roll Functions: each one reshapes the notes and undoes in one step", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const roll = page.locator(".pianoroll");
  const functions = roll.locator("select", { hasText: "Functions…" });

  /** Sets the notes, applies `fn`, checks the result, then that one undo restores them. */
  const check = async (fn: string, notes: NoteSpec[], expectFn: (p: Project) => boolean | void, what: string) => {
    await setNotes(page, request, notes);
    const before = brief(await project(request));
    await functions.selectOption(fn);
    await expectProject(request, (p) => brief(p).join() !== before.join() || notesOf(p).some((x) => x.velocity !== 0.5), `${fn} changes the notes`);
    await expectProject(request, expectFn, `${fn}: ${what}`);
    await page.keyboard.press("Control+z");
    await expectProject(request, (p) => brief(p).join() === before.join() && notesOf(p).every((x) => x.velocity === 0.5), `${fn} undoes in one step`);
  };

  await check("Legato", [n(60, 0, 0.25), n(64, 1, 0.25), n(67, 3, 0.5)], (p) => brief(p).join() === "60@0+1,64@1+2,67@3+0.5", "each note runs to the next");
  await check("Reverse", [n(60, 0, 0.25), n(64, 1, 0.25), n(67, 3, 0.5)], (p) => brief(p).join() === "67@0+0.5,64@2.25+0.25,60@3.25+0.25", "mirrored in time");
  await check("Velocity +10%", [n(60, 0), n(64, 1)], (p) => notesOf(p).every((x) => Math.abs(x.velocity - 0.55) < 1e-6), "louder");
  await check("Velocity −10%", [n(60, 0), n(64, 1)], (p) => notesOf(p).every((x) => Math.abs(x.velocity - 0.45) < 1e-6), "softer");
  await check("Octave down", [n(60, 0), n(64, 1)], (p) => brief(p).join() === "48@0+1,52@1+1", "an octave lower");
  await check("Arpeggiate down", [n(60, 0), n(64, 0), n(67, 0)], (p) => brief(p).join() === "67@0+0.25,64@0.25+0.25,60@0.5+0.25", "a run down at the grid");
  await check("Strum", [n(60, 0), n(64, 0), n(67, 0)], (p) => brief(p).join() === "60@0+1,64@0.03125+0.96875,67@0.0625+0.9375", "low to high, ends kept");
  await check("Invert down", [n(60, 0), n(64, 0), n(67, 0)], (p) => brief(p).join() === "55@0+1,60@0+1,64@0+1", "the top note down an octave");
  await check("Glue", [n(60, 0), n(60, 1), n(64, 0)], (p) => brief(p).join() === "60@0+2,64@0+1", "touching same-pitch notes join");
  await check("Chop", [n(60, 0, 1)], (p) => brief(p).join() === "60@0+0.25,60@0.25+0.25,60@0.5+0.25,60@0.75+0.25", "cut at the grid");
  await check("Humanise", [n(60, 0), n(64, 1), n(67, 2), n(72, 3)], (p) => {
    const ns = sorted(p);
    return ns.length === 4 && ns.every((x, i) => Math.abs(x.start - i) <= 0.05 + 1e-9 && Math.abs(x.velocity - 0.5) <= 0.08 + 1e-6);
  }, "small offsets only");

  // Fold to scale follows the highlighted scale: C major moves C# and F# to C and F.
  await roll.locator(".pr-field", { hasText: "Scale" }).locator("select").nth(1).selectOption("Major");
  await check("Fold to scale", [n(61, 0), n(66, 1)], (p) => brief(p).join() === "60@0+1,65@1+1", "on the scale");
});
