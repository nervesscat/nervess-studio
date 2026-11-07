import { expect, expectProject, lanesAt, test } from "./fixtures";

/** A 16-bit mono WAV, `seconds` long. */
function wav(seconds: number, rate = 48_000): Buffer {
  // Two phrases, 0.5..1.5 s and 2.5..3.5 s, in silence.
  const frames = Math.round(seconds * rate);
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
    const t = i / rate;
    const on = (t > 0.5 && t < 1.5) || (t > 2.5 && t < 3.5);
    buf.writeInt16LE(on ? Math.round(Math.sin((2 * Math.PI * 220 * i) / rate) * 0.6 * 32767) : 0, 44 + i * 2);
  }
  return buf;
}

test("strip silence in the audio clip editor keeps the two phrases, one undo step", async ({ studio: page, request }) => {
  const r = await request.post("/api/import/audio?name=phrases.wav&add_track=true", { headers: { "content-type": "audio/wav" }, data: wav(4) });
  expect(r.ok()).toBe(true);
  await expectProject(request, (p) => p.clips.length === 1);
  await expect(page.getByText("1 tracks · 1 clips")).toBeVisible();
  const { lanes, position } = await lanesAt(page, 3, 0);
  await lanes.click({ position });
  await expect(page.getByTestId("audioclip-wave")).toBeVisible();
  await page.getByRole("button", { name: "Strip silence" }).click();
  const p = await expectProject(request, (p) => p.clips.length === 2, "two phrases kept");
  const starts = p.clips.map((c) => c.start).sort((a, b) => a - b);
  expect(starts[0]).toBeCloseTo(0.99, 1);
  expect(starts[1]).toBeCloseTo(4.99, 1);
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.clips.length === 1, "undone in one step");
});
