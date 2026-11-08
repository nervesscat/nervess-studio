// A full project survives Save → New → Open unchanged: tempo, signature, loop, markers, tracks
// with instruments, effects, params, bypass, mixer, sends, a return, clips and notes; the UI
// then shows it in the track headers, the loop button and the mixer.

import type { Project } from "../src/api/types";
import { expect, expectProject, project, test } from "./fixtures";

/** The project without what a save/open legitimately changes (file state, undo history, revision). */
const content = (p: Project) => {
  // Session state, not the project: undo history (and its labels) does not survive an open.
  const { file: _f, can_undo: _u, can_redo: _r, undo_label: _ul, redo_label: _rl, revision: _v, ...rest } = p as Project & {
    can_undo?: boolean;
    can_redo?: boolean;
    undo_label?: string | null;
    redo_label?: string | null;
    revision?: number;
  };
  return rest;
};

test("save, new and open bring back the whole project", async ({ studio: page, request }) => {
  const post = async (commands: object[]) => {
    const r = await request.post("/api/commands", { data: { commands } });
    expect(r.ok(), await r.text()).toBe(true);
    return (await r.json()).outcomes.map((o: { created: number[] }) => o.created[0]) as number[];
  };
  const [lead, ret] = await post([
    { type: "add_track", name: "Lead", kind: "instrument" },
    { type: "add_track", name: "Verb", kind: "return" },
  ]);
  await post([
    { type: "set_tempo", bpm: 93.5 },
    { type: "set_time_signature", numerator: 3, denominator: 4 },
    { type: "set_loop_region", region: [3, 15] },
    { type: "add_marker", beat: 6, name: "Verse", color: null },
    { type: "set_instrument", track: lead, kind: "synth.poly", name: null },
    { type: "add_effect", track: lead, kind: "fx.delay", name: null, index: null },
    { type: "add_effect", track: ret, kind: "fx.drive", name: null, index: null },
    { type: "set_track_volume", track: lead, volume_db: -4.5 },
    { type: "set_track_pan", track: lead, pan: -0.25 },
    { type: "set_send", track: lead, target: ret, level_db: -9, pre_fader: true },
    { type: "add_midi_clip", track: lead, start: 3, length: 6, name: "Riff" },
  ]);
  let p = await project(request);
  const leadTrack = p.tracks.find((t) => t.id === lead)!;
  const poly = leadTrack.instrument!;
  const delay = leadTrack.bus.effects[0];
  await post([
    { type: "set_param", device: poly.id, param: "cutoff", value: 1234.5 },
    { type: "set_bypass", device: delay.id, bypass: true },
    {
      type: "add_notes",
      clip: p.clips[0].id,
      notes: [
        { pitch: 60, start: 0, length: 1, velocity: 0.5 },
        { pitch: 67, start: 1.5, length: 0.25, velocity: 0.9 },
      ],
    },
  ]);
  const before = await project(request);

  // Save as, from the keyboard.
  const name = `roundtrip ${Date.now()}`;
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+Shift+s");
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("textbox").fill(name);
  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  p = await expectProject(request, (p) => p.file?.dirty === false && !!p.file.path, "saved");
  const path = p.file!.path!;
  // An "Untitled" project takes the name it is saved under; nothing else changes.
  expect(p.name).toBe(name);
  before.name = name;

  // New, then Ctrl+O and the recent entry.
  await page.getByRole("menubar").getByRole("menuitem", { name: "File" }).click();
  await page.locator(".cm-label", { hasText: /^New project$/ }).click();
  await expectProject(request, (p) => p.tracks.length === 0, "new project");
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+o");
  await dialog.locator(".fd-item", { hasText: name }).first().click();
  await dialog.getByRole("button", { name: "Open", exact: true }).click();
  const after = await expectProject(request, (p) => p.tracks.length === 2 && p.file?.path === path, "opened");

  expect(content(after)).toEqual(content(before));

  // And the UI shows it.
  await expect(page.locator('[data-testid="track-header"]')).toHaveCount(2);
  await expect(page.locator(".tp").getByTitle(/^Loop/)).toHaveClass(/\bon\b/);
  await page.getByRole("tab", { name: /Mixer/ }).click();
  const strip = page.locator(`[data-testid="mixer-strip"][data-track-id="${lead}"]`);
  await expect(strip.getByRole("slider", { name: "Lead", exact: true })).toHaveAttribute("aria-valuetext", /-4\.5/);
  await expect(strip.getByRole("slider", { name: "Lead send to Verb" })).toBeVisible();
});
