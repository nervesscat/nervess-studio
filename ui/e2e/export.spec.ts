// Export audio from the dialog (Ctrl+Shift+E): a mix of a two-track song is written as a WAV
// with sound in it, and stems write one file per track next to it.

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
  await dialog.locator(".ex-inline input[type=number]").fill("0.5");
  await dialog.getByRole("button", { name: "Export", exact: true }).click();
  const mix = dialog.locator(".ex-file").first();
  await expect(mix).toBeVisible({ timeout: 20_000 });
  await expect(mix.locator(".fd-name")).toHaveText("Mix");
  await expect(mix).not.toContainText("-inf");

  // The file is a WAV of about 4 beats at 120 BPM plus the tail.
  const path = (await mix.locator(".fd-path").textContent())!;
  expect(path).toContain(name);
  expect(existsSync(path), `${path} exists`).toBe(true);
  const wav = readFileSync(path);
  expect(wav.subarray(0, 4).toString()).toBe("RIFF");
  expect(wav.subarray(8, 12).toString()).toBe("WAVE");
  expect(wav.length).toBeGreaterThan(48_000 * 2 * 3 * 2);

  // Stems: one file per track, each with sound.
  await dialog.getByLabel(/stems/i).first().check();
  await dialog.getByRole("button", { name: /Export/ }).last().click();
  await expect(dialog.locator(".ex-file")).toHaveCount(2, { timeout: 20_000 });
  for (const row of await dialog.locator(".ex-file").all()) {
    await expect(row).not.toContainText("-inf");
    expect(existsSync((await row.locator(".fd-path").textContent())!)).toBe(true);
  }
  await expect(dialog.locator(".ex-file .fd-name")).toHaveText(["Lead", "Bass"]);
});
