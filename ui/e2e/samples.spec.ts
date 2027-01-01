import { expect, expectProject, shot, test } from "./fixtures";

/** A short 16-bit mono WAV of a decaying sine. */
function wav(seconds: number, hz: number): Buffer {
  const rate = 44_100;
  const n = Math.round(seconds * rate);
  const b = Buffer.alloc(44 + n * 2);
  b.write("RIFF", 0);
  b.writeUInt32LE(36 + n * 2, 4);
  b.write("WAVEfmt ", 8);
  b.writeUInt32LE(16, 16);
  b.writeUInt16LE(1, 20);
  b.writeUInt16LE(1, 22);
  b.writeUInt32LE(rate, 24);
  b.writeUInt32LE(rate * 2, 28);
  b.writeUInt16LE(2, 32);
  b.writeUInt16LE(16, 34);
  b.write("data", 36);
  b.writeUInt32LE(n * 2, 40);
  for (let i = 0; i < n; i++) b.writeInt16LE(Math.round(12000 * Math.sin((2 * Math.PI * hz * i) / rate) * Math.exp(-i / rate)), 44 + i * 2);
  return b;
}

test("lists stored samples in the browser and places them on the playlist", async ({ studio: page, request }, testInfo) => {
  for (const [name, s, hz] of [["e2e kick", 0.5, 60], ["e2e pad", 2, 220]] as const) {
    const r = await request.post(`/api/import/audio?name=${encodeURIComponent(name)}.wav`, {
      headers: { "content-type": "audio/wav" },
      data: wav(s, hz),
    });
    expect(r.ok()).toBe(true);
  }
  await page.reload();
  const samples = page.getByTestId("browser-samples");
  await expect(samples.locator(".br-sample", { hasText: "e2e kick" })).toBeVisible();

  // Double-click: a new audio track named after the sample, the clip at the playhead.
  await samples.locator(".br-sample", { hasText: "e2e kick" }).dblclick();
  let p = await expectProject(request, (p) => p.clips.length === 1, "the kick is placed");
  expect(p.tracks[0]).toMatchObject({ kind: "audio", name: "e2e kick" });
  expect(p.clips[0].start).toBe(0);

  // Drag the pad onto that track's lane, around beat 8.
  const lanes = page.getByTestId("playlist-lanes");
  const px = Number(await lanes.getAttribute("data-px-per-beat"));
  const th = Number(await lanes.getAttribute("data-track-h"));
  await samples.locator(".br-sample", { hasText: "e2e pad" }).dragTo(lanes, { targetPosition: { x: 8 * px + 3, y: th / 2 } });
  p = await expectProject(request, (p) => p.clips.length === 2, "the pad is placed");
  const pad = p.clips.find((c) => c.name === "e2e pad")!;
  expect(pad.track).toBe(p.tracks[0].id);
  expect(pad.start).toBe(8);

  // Placing never stores a second copy, and the search filters samples too.
  const list = await (await request.get("/api/samples")).json();
  expect(list.filter((s: { name: string }) => s.name.startsWith("e2e"))).toHaveLength(2);
  await page.getByPlaceholder("Search devices and presets").fill("e2e pad");
  await expect(samples.locator(".br-sample")).toHaveCount(1);
  await shot(page, testInfo, "samples");
});

test("a sample held over the playlist shows the bar and the track it would land on", async ({ studio: page, request }) => {
  const add = (name: string, kind: string) => request.post("/api/commands", { data: { commands: [{ type: "add_track", name, kind, color: null, index: null }] } });
  await add("Keys", "instrument");
  await add("Vocals", "audio");
  await expect(page.getByText("2 tracks · 0 clips")).toBeVisible();
  const lanes = page.getByTestId("playlist-lanes");
  const box = (await lanes.boundingBox())!;
  const px = Number(await lanes.getAttribute("data-px-per-beat"));
  const th = Number(await lanes.getAttribute("data-track-h"));
  const dataTransfer = await page.evaluateHandle(() => {
    const d = new DataTransfer();
    d.setData("application/x-nervess-sample", "{}");
    return d;
  });
  const over = (beat: number, row: number) => lanes.dispatchEvent("dragover", { dataTransfer, clientX: box.x + beat * px + 2, clientY: box.y + (row + 0.5) * th });
  const mark = page.locator(".pl-drop-at");
  await over(8, 1);
  await expect(mark).toHaveText("3:1 · Vocals");
  // A synth's track cannot hold it: it makes its own.
  await over(8, 0);
  await expect(mark).toHaveText("3:1 · new track");
});
