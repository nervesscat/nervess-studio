import { expect, expectProject, shot, test } from "./fixtures";

/** A 16-bit mono WAV: `seconds` long, silent for the first half, a loud 220 Hz sine after. */
function wav(seconds: number, rate = 48_000): Buffer {
  const frames = Math.round(seconds * rate);
  const buf = Buffer.alloc(44 + frames * 2);
  buf.write("RIFF", 0);
  buf.writeUInt32LE(36 + frames * 2, 4);
  buf.write("WAVEfmt ", 8);
  buf.writeUInt32LE(16, 16);
  buf.writeUInt16LE(1, 20); // PCM
  buf.writeUInt16LE(1, 22); // mono
  buf.writeUInt32LE(rate, 24);
  buf.writeUInt32LE(rate * 2, 28);
  buf.writeUInt16LE(2, 32);
  buf.writeUInt16LE(16, 34);
  buf.write("data", 36);
  buf.writeUInt32LE(frames * 2, 40);
  for (let i = 0; i < frames; i++) {
    const v = i < frames / 2 ? 0 : Math.sin((2 * Math.PI * 220 * i) / rate) * 0.9;
    buf.writeInt16LE(Math.round(v * 32767), 44 + i * 2);
  }
  return buf;
}

test("an imported sample's clip draws its waveform from the studio's peaks", async ({ studio: page, request }, testInfo) => {
  const peaks = page.waitForResponse((r) => r.url().includes("/api/samples/peaks"));
  // Four seconds at 120 bpm: an eight-beat clip on a new audio track.
  const r = await request.post("/api/import/audio?name=half-silent.wav&add_track=true", {
    headers: { "content-type": "audio/wav" },
    data: wav(4),
  });
  expect(r.ok()).toBe(true);
  const p = await expectProject(request, (p) => p.clips.length === 1 && p.clips[0].content.type === "audio");
  expect(p.clips[0].length).toBeCloseTo(8);

  const res = await peaks;
  expect(res.status()).toBe(200);
  // The UI asks for the compact form (api/peaksBinary.ts): a 32-byte header, i16 min then max.
  expect(res.headers()["content-type"]).toContain("octet-stream");
  const b = await res.body();
  expect(b.subarray(0, 4).toString()).toBe("NPK1");
  const rate = b.readUInt32LE(4);
  const n = b.readUInt32LE(16);
  expect(b.readDoubleLE(24) / rate).toBeCloseTo(4);
  let loudest = 0;
  for (let i = 0; i < n; i++) loudest = Math.max(loudest, b.readInt16LE(32 + n * 2 + i * 2) / 32767);
  expect(loudest).toBeGreaterThan(0.8);

  // Above the centre line, the loud half of the clip is painted and the silent half is not.
  const lanes = page.getByTestId("playlist-lanes");
  await expect
    .poll(() =>
      lanes.evaluate((el, clip) => {
        const c = el as HTMLCanvasElement;
        const dpr = c.width / c.clientWidth;
        const ppb = Number(c.dataset.pxPerBeat);
        const trackH = Number(c.dataset.trackH);
        const ctx = c.getContext("2d")!;
        // The clip's content area sits under a 14 px title strip; sample a third of the way up.
        const y = Math.round((1 + 14 + 2 + (trackH - 2 - 14 - 4) * 0.25) * dpr);
        const px = (beat: number) => [...ctx.getImageData(Math.round((clip.start + beat) * ppb * dpr), y, 1, 1).data];
        return JSON.stringify(px(2)) !== JSON.stringify(px(6)) && JSON.stringify(px(1.5)) === JSON.stringify(px(2.5));
      }, p.clips[0]),
    )
    .toBe(true);
  await shot(page, testInfo, "audio-clip-waveform");
});
