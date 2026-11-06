import { expect, expectProject, lanesAt, shot, test } from "./fixtures";

/** A 16-bit mono WAV of a 220 Hz sine, `seconds` long. */
function wav(seconds: number, rate = 48_000): Buffer {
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
  for (let i = 0; i < frames; i++) buf.writeInt16LE(Math.round(Math.sin((2 * Math.PI * 220 * i) / rate) * 0.6 * 32767), 44 + i * 2);
  return buf;
}

test("an audio clip's fade-out handle in the playlist drags out a fade, one undo step", async ({ studio: page, request }, testInfo) => {
  const r = await request.post("/api/import/audio?name=tone.wav&add_track=true", { headers: { "content-type": "audio/wav" }, data: wav(4) });
  expect(r.ok()).toBe(true);
  await expectProject(request, (p) => p.clips.length === 1);
  await expect(page.getByText("1 tracks · 1 clips")).toBeVisible();
  const { lanes, position } = await lanesAt(page, 4, 0);
  const box = (await lanes.boundingBox())!;
  const ppb = Number(await lanes.getAttribute("data-px-per-beat"));
  const th = Number(await lanes.getAttribute("data-track-h"));
  // Hover the clip so its handles show, then grab the top-right one (the 8-beat clip's end).
  await page.mouse.move(box.x + position.x, box.y + position.y);
  const end = box.x + 8 * ppb - 4;
  const top = box.y + (position.y - th / 2) + 1 + 3;
  await page.mouse.move(end, top);
  await page.mouse.down();
  await page.mouse.move(end - 2 * ppb, top, { steps: 8 });
  await page.mouse.up();
  await expectProject(
    request,
    (p) => p.clips[0].content.type === "audio" && Math.abs(p.clips[0].content.fade_out_beats - 2) < 0.3 && p.clips[0].start === 0 && p.clips[0].length === 8,
    "a 2-beat fade-out, the clip unmoved",
  );
  await shot(page, testInfo, "playlist-fade");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.clips[0].content.type === "audio" && p.clips[0].content.fade_out_beats === 0, "undone");
});
