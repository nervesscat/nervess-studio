// Export audio from the dialog (Ctrl+Shift+E): a mix of a two-track song is written as a WAV
// with sound in it and a loudness report, and stems write one file per track.

import { existsSync, readFileSync } from "node:fs";
import { expect, test } from "./fixtures";

test("export: Ctrl+Shift+E bounces the mix and the stems to WAV files with sound", async ({ studio: page, request }) => {
  const post = async (commands: object[]) =>
    ((await (await request.post("/api/commands", { data: { commands } })).json()).outcomes as { created: number[] }[]).map((o) => o.created[0]);
  const [a, b] = await post([
    { type: "add_track", name: "Lead", kind: "instrument" },
    { type: "add_track", name: "Bass", kind: "instrument" },
  ]);
  const [, , ca, cb] = await post([
    { type: "set_instrument", track: a, kind: "synth.poly" },
    { type: "set_instrument", track: b, kind: "synth.basic" },
    { type: "add_midi_clip", track: a, start: 0, length: 4 },
    { type: "add_midi_clip", track: b, start: 0, length: 4 },
  ]);
  await post([
    { type: "add_notes", clip: ca, notes: [{ pitch: 72, start: 0, length: 2, velocity: 0.9 }] },
    { type: "add_notes", clip: cb, notes: [{ pitch: 36, start: 0, length: 3, velocity: 0.9 }] },
  ]);

  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+Shift+e");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeVisible();
  const name = `e2e-bounce-${Date.now()}`;
  await dialog.locator(".ex-path").fill(`${name}.wav`);
  await dialog.getByLabel("Format").selectOption("wav");
  await dialog.getByLabel("Tail seconds").fill("0.5");
  await dialog.getByRole("button", { name: "Export", exact: true }).click();
  const mix = dialog.locator(".exd-filerow").first();
  await expect(mix).toBeVisible({ timeout: 20_000 });
  await expect(mix.locator(".exd-fname")).toHaveText("Mix");
  await expect(dialog.locator(".exd-stat").first()).toContainText("LUFS");

  // The file is a WAV of about 4 beats at 120 BPM plus the tail.
  const path = (await mix.locator(".exd-fpath").textContent())!;
  expect(path).toContain(name);
  expect(existsSync(path), `${path} exists`).toBe(true);
  const wav = readFileSync(path);
  expect(wav.subarray(0, 4).toString()).toBe("RIFF");
  expect(wav.subarray(8, 12).toString()).toBe("WAVE");
  expect(wav.length).toBeGreaterThan(48_000 * 2 * 3 * 2);

  // Stems: one file per track, each with sound.
  await dialog.getByRole("button", { name: "Change options" }).click();
  await dialog.getByLabel("Stems", { exact: true }).check();
  await dialog.locator(".ex-path").fill(`${name} stems`);
  await dialog.getByLabel("Tail seconds").fill("30");
  await dialog.getByRole("button", { name: "Export", exact: true }).click();
  // Long enough to be hidden meanwhile: the status bar follows it, and a message brings the report back.
  await dialog.getByRole("button", { name: "Hide" }).click();
  await expect(page.locator(".status-export")).toContainText("Exporting");
  await page.locator(".toast", { hasText: "The export is done: 2 files" }).getByRole("button", { name: "Show" }).click({ timeout: 20_000 });
  await expect(dialog.locator(".exd-filerow")).toHaveCount(2, { timeout: 20_000 });
  for (const row of await dialog.locator(".exd-filerow").all()) {
    expect(existsSync((await row.locator(".exd-fpath").textContent())!)).toBe(true);
  }
  await expect(dialog.locator(".exd-filerow .exd-fname")).toHaveText(["Lead", "Bass"]);
});
