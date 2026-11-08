import { expect, expectProject, lanesAt, shot, test } from "./fixtures";

/** A 16-bit mono WAV, 4 s, with a decaying hit on each beat at 120 bpm (every 0.5 s). */
function hitsWav(rate = 48_000): Buffer {
  const frames = 4 * rate;
  const buf = Buffer.alloc(44 + frames * 2);
  buf.write("RIFF", 0);
  buf.writeUInt32LE(36 + frames * 2, 4);
  buf.write("WAVEfmt ", 8);
  buf.writeUInt32LE(16, 16);
  buf.writeUInt16LE(1, 20);
  buf.writeUInt16LE(1, 22);
  buf.writeUInt32LE(rate, 24);
  buf.writeUInt32LE(rate * 2, 28);
  buf.writeUInt16LE(2, 32);
  buf.writeUInt16LE(16, 34);
  buf.write("data", 36);
  buf.writeUInt32LE(frames * 2, 40);
  for (let i = 0; i < frames; i++) {
    const n = i % (rate / 2);
    const v = n > 100 ? 0.8 * Math.exp(-(n - 100) / 1500) * Math.sin((2 * Math.PI * 150 * (n - 100)) / rate) : 0;
    buf.writeInt16LE(Math.round(v * 32767), 44 + i * 2);
  }
  return buf;
}

test("the audio clip editor shows a loop's transients and slices it there, one undo step", async ({ studio: page, request }, testInfo) => {
  const r = await request.post("/api/import/audio?name=hits.wav&add_track=true", { headers: { "content-type": "audio/wav" }, data: hitsWav() });
  expect(r.ok()).toBe(true);
  await expectProject(request, (p) => p.clips.length === 1);
  await expect(page.getByText("1 tracks · 1 clips")).toBeVisible();
  const { lanes, position } = await lanesAt(page, 2, 0);
  await lanes.click({ position });
  await expect(page.getByTestId("audioclip-wave")).toBeVisible();

  await page.getByRole("button", { name: "Transients" }).click();
  await expect(page.getByText("8 hits")).toBeVisible();
  await shot(page, testInfo, "transients");

  await page.getByRole("button", { name: "Slice", exact: true }).click();
  await expectProject(request, (p) => p.clips.length === 8, "sliced into 8 pieces");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.clips.length === 1, "undone in one step");
});
