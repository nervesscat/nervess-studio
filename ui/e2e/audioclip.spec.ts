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

test("the audio clip editor drags a fade, draws a gain point and reverses, one undo each", async ({ studio: page, request }, testInfo) => {
  const r = await request.post("/api/import/audio?name=tone.wav&add_track=true", { headers: { "content-type": "audio/wav" }, data: wav(4) });
  expect(r.ok()).toBe(true);
  await expectProject(request, (p) => p.clips.length === 1);
  await expect(page.getByText("1 tracks · 1 clips")).toBeVisible();
  // Selecting the clip opens it in the editor.
  const { lanes, position } = await lanesAt(page, 2, 0);
  await lanes.click({ position });
  const wave = page.getByTestId("audioclip-wave");
  await expect(wave).toBeVisible();
  const box = (await wave.boundingBox())!;
  const ppb = Number(await wave.getAttribute("data-px-per-beat"));
  const scroll = Number(await wave.getAttribute("data-scroll-beat"));
  const x = (beat: number) => box.x + 12 + (beat - scroll) * ppb;

  // The fade-in handle at the clip's top-left corner, dragged to beat 2.
  await page.mouse.move(x(0), box.y + 22);
  await page.mouse.down();
  await page.mouse.move(x(2), box.y + 22, { steps: 8 });
  await page.mouse.up();
  let p = await expectProject(request, (p) => p.clips[0].content.type === "audio" && Math.abs(p.clips[0].content.fade_in_beats - 2) < 0.1, "fade-in of 2 beats");

  // A click on the gain line (0 dB sits 70% up the lane) adds an envelope point.
  const top = 24;
  const bottom = box.height - 6;
  const lineY = box.y + bottom - 0.7 * (bottom - top);
  await page.mouse.click(x(5), lineY);
  p = await expectProject(
    request,
    (p) => p.clips[0].content.type === "audio" && (p.clips[0].content.props?.gain_envelope?.length ?? 0) === 1,
    "one envelope point",
  );

  await page.getByRole("button", { name: "Reverse" }).click();
  p = await expectProject(request, (p) => p.clips[0].content.type === "audio" && p.clips[0].content.props?.reversed === true, "reversed");
  await shot(page, testInfo, "audio-clip-editor");

  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.clips[0].content.type === "audio" && !p.clips[0].content.props?.reversed, "reverse undone");
});
