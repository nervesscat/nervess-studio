// The undo history (Ctrl+Alt+Z) jumps back and forward several steps; the command palette
// (Ctrl+K) runs an action and adds a device by name; Ctrl+I imports a MIDI file as a clip.

import { addTrackFromUi, expect, expectProject, project, test } from "./fixtures";

/** A one-track Standard MIDI File: C4 then E4, a quarter note each (480 ticks per quarter). */
function smf(): Buffer {
  const ev = [
    [0x00, 0x90, 60, 100],
    [0x83, 0x60, 0x80, 60, 0],
    [0x00, 0x90, 64, 100],
    [0x83, 0x60, 0x80, 64, 0],
    [0x00, 0xff, 0x2f, 0x00],
  ].flat();
  const track = Buffer.concat([Buffer.from("MTrk"), Buffer.from([0, 0, 0, ev.length]), Buffer.from(ev)]);
  const head = Buffer.from([0x4d, 0x54, 0x68, 0x64, 0, 0, 0, 6, 0, 0, 0, 1, 0x01, 0xe0]);
  return Buffer.concat([head, track]);
}

test("undo history: jump to the start and back to the latest step", async ({ studio: page, request }) => {
  for (let i = 0; i < 3; i++) await addTrackFromUi(page, request);
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+Alt+z");
  const sheet = page.getByRole("dialog", { name: "Undo history" });
  await expect(sheet).toBeVisible();
  const rows = sheet.locator(".uh-row");
  await expect(rows).toHaveCount(4);
  await expect(sheet.locator(".uh-row.is-current")).toHaveCount(1);

  // The base row: everything undone.
  await sheet.locator(".uh-row.is-base").click();
  await expectProject(request, (p) => p.tracks.length === 0 && p.can_redo === true, "back to the start");

  // Reopen if it closed; the newest row redoes all three.
  if (!(await sheet.isVisible())) await page.keyboard.press("Control+Alt+z");
  await expect(rows).toHaveCount(4);
  // A row jumps relative to the step the sheet shows as current, which it refetches a moment
  // after the project changes: wait for the base row to be current first.
  await expect(sheet.locator(".uh-row.is-base")).toHaveClass(/is-current/);
  const newest = sheet.locator(".uh-row:not(.is-base)").first();
  await newest.click();
  await expectProject(request, (p) => p.tracks.length === 3 && p.can_redo === false, "forward to the latest");
  if (await sheet.isVisible()) await page.keyboard.press("Escape");
  await expect(sheet).toHaveCount(0);
});

test("command palette: run an action and add an instrument by name", async ({ studio: page, request }) => {
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+k");
  const input = page.getByPlaceholder("Type an action, device, track…");
  await expect(input).toBeVisible();
  await input.fill("Tempo +1");
  await input.press("Enter");
  await expectProject(request, (p) => p.tempo_bpm === 121, "tempo +1 from the palette");
  await expect(input).toHaveCount(0);

  await page.keyboard.press("Control+k");
  await input.fill("Organ");
  await input.press("Enter");
  await expectProject(request, (p) => p.tracks.some((t) => t.instrument?.kind === "synth.organ"), "an organ added");
});

test("Ctrl+I imports a MIDI file as a clip with its notes", async ({ studio: page, request }) => {
  await page.locator(".panel.pl").focus();
  const chooser = page.waitForEvent("filechooser");
  await page.keyboard.press("Control+i");
  await (await chooser).setFiles({ name: "two-notes.mid", mimeType: "audio/midi", buffer: smf() });
  const p = await expectProject(request, (p) => p.clips.some((c) => c.content.type === "midi" && c.content.notes.length === 2), "imported");
  const clip = p.clips.find((c) => c.content.type === "midi")!;
  const notes = clip.content.type === "midi" ? [...clip.content.notes].sort((a, b) => a.start - b.start) : [];
  expect(notes.map((n) => [n.pitch, n.start, n.length])).toEqual([
    [60, 0, 1],
    [64, 1, 1],
  ]);
  expect((await project(request)).tracks.length).toBeGreaterThan(0);
});

test("a click beside a form keeps what was typed in it", async ({ studio: page }) => {
  const open = async () => {
    await page.getByRole("menuitem", { name: "File", exact: true }).click();
    await page.locator(".cm-label", { hasText: "Project info and notes…" }).click();
  };
  const form = page.getByRole("dialog", { name: "Project info" });
  // Nothing typed: the click closes it.
  await open();
  await expect(form).toBeVisible();
  await page.mouse.click(20, 600);
  await expect(form).toHaveCount(0);

  await open();
  await form.getByRole("textbox", { name: "Notes" }).fill("A better bass in the chorus");
  await page.mouse.click(20, 600);
  await expect(form.getByRole("textbox", { name: "Notes" })).toHaveValue("A better bass in the chorus");
  await page.keyboard.press("Escape");
  await expect(form).toHaveCount(0);
});
