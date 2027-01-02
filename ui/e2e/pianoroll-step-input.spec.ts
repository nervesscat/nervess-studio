import type { WebSocketRoute } from "@playwright/test";
import type { Note } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, lanesAt, shot, test } from "./fixtures";

const notesOf = (p: { clips: { content: { type: string; notes?: Note[] } }[] }) => {
  const c = p.clips[0];
  return c.content.type === "midi" ? (c.content.notes ?? []) : [];
};

test("piano roll: step input from a MIDI keyboard, chords, rests, growing the clip, one undo per step", async ({ studio: page, request }, testInfo) => {
  // Stand between the UI and the studio's socket, to play "keys" as `midi_in` messages.
  let socket: WebSocketRoute | null = null;
  await page.routeWebSocket(/\/ws$/, (ws) => {
    ws.connectToServer();
    socket = ws;
  });
  await page.reload();
  await expect(page.getByRole("button", { name: "+ Track" })).toBeVisible();
  await expect.poll(() => socket !== null).toBe(true);
  const key = (kind: "note_on" | "note_off", number: number, value = 100) =>
    socket!.send(JSON.stringify({ type: "midi_in", port: "Keys", kind, channel: 0, number, value }));

  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip is added");
  const roll = page.locator(".pianoroll");
  await expect(page.getByTestId("pianoroll-grid")).toBeVisible();

  // Off: keys do nothing to the clip.
  key("note_on", 72);
  key("note_off", 72, 0);
  const step = page.getByTestId("pianoroll-step");
  await step.getByRole("button", { name: "Step" }).click();
  await expect(step).toHaveAttribute("data-on", "true");
  expect(notesOf(await expectProject(request, () => true))).toHaveLength(0);

  // Quarter-note steps.
  await step.getByRole("combobox", { name: "Step length" }).selectOption({ label: "1/4" });

  // One key: a note at beat 0. A chord (keys held together): one step at beat 1.
  key("note_on", 60, 127);
  key("note_off", 60, 0);
  let p = await expectProject(request, (p) => notesOf(p).length === 1, "a stepped note");
  expect(notesOf(p)[0]).toMatchObject({ pitch: 60, start: 0, length: 1, velocity: 1 });
  key("note_on", 64);
  key("note_on", 67);
  key("note_off", 64, 0);
  // Velocity 0 note-ons are note-offs too.
  key("note_on", 67, 0);
  p = await expectProject(request, (p) => notesOf(p).length === 3, "a stepped chord");
  expect(notesOf(p).filter((n) => n.start === 1).map((n) => n.pitch).sort()).toEqual([64, 67]);

  // A rest, then a note at beat 3; three more steps run past the 4-beat clip, which grows a bar.
  await step.getByRole("button", { name: "Rest" }).click();
  key("note_on", 62);
  key("note_off", 62, 0);
  p = await expectProject(request, (p) => notesOf(p).some((n) => n.pitch === 62), "after a rest");
  expect(notesOf(p).find((n) => n.pitch === 62)!.start).toBe(3);
  key("note_on", 65);
  key("note_off", 65, 0);
  p = await expectProject(request, (p) => p.clips[0].length === 8, "the clip grows to two bars");
  expect(notesOf(p).find((n) => n.pitch === 65)!.start).toBe(4);
  await shot(page, testInfo, "step-input");

  // Each step is one undo step (the growing one included).
  await page.keyboard.press("Control+z");
  p = await expectProject(request, (p) => notesOf(p).length === 4 && p.clips[0].length === 4, "one undo takes the last step");
  await expect(roll).toBeVisible();
});

test("piano roll: step input from the computer keys", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip is added");
  await page.getByTestId("pianoroll-step").getByRole("button", { name: "Step" }).click();
  await page.getByRole("button", { name: "⌨" }).click();
  for (const k of ["a", "d"]) await page.keyboard.press(k);
  const p = await expectProject(request, (p) => notesOf(p).length === 2, "two stepped notes");
  expect(notesOf(p).map((n) => [n.pitch, n.start])).toEqual([[60, 0], [64, 0.25]]);
});
