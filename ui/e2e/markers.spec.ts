import { answerNext, expect, expectProject, shot, test } from "./fixtures";

// Layout of the ruler (src/panels/Playlist): bar numbers, then the marker strip at its bottom.
const MARKER_STRIP = 15;

test("adds markers, jumps between them and loops a section", async ({ studio: page, request }, testInfo) => {
  const ruler = page.locator("canvas.pl-ruler");
  const lanes = page.getByTestId("playlist-lanes");
  const px = Number(await lanes.getAttribute("data-px-per-beat"));
  const box = (await ruler.boundingBox())!;
  const strip = (beat: number) => ({ x: box.x + beat * px + 1, y: box.y + box.height - MARKER_STRIP / 2 });

  // Double-click the strip: a named marker on the grid (the name comes from a prompt).
  void answerNext(page, "Verse");
  await page.mouse.dblclick(strip(8).x, strip(8).y);
  await expectProject(request, (p) => p.markers.length === 1 && p.markers[0].name === "Verse" && p.markers[0].beat === 8);

  // Alt+T: a marker at the playhead.
  await request.post("/api/transport", { data: { action: "seek", beats: 16 } });
  await page.locator(".panel.pl").focus();
  void answerNext(page, "Chorus");
  await page.keyboard.press("Alt+t");
  await expectProject(request, (p) => p.markers.map((m) => m.name).join() === "Verse,Chorus");

  // [ and ] step the playhead between markers (the playlist has focus again after the prompt).
  await page.locator(".panel.pl").focus();
  const position = async () => (await (await request.get("/api/transport")).json()).position_beats as number;
  // The keys read the UI's copy of the markers, which arrives over the socket: press until it
  // has them (another press at the first or last marker does nothing).
  const step = (key: string) => async () => {
    await page.keyboard.press(key);
    return position();
  };
  await expect.poll(step("[")).toBe(8);
  await expect.poll(step("]")).toBe(16);

  // A click on an empty part of the strip seeks there.
  await page.mouse.click(strip(4).x, strip(4).y);
  await expect.poll(position).toBe(4);

  // Ctrl-click a marker: loop its section (to the next marker).
  await page.keyboard.down("Control");
  await page.mouse.click(strip(8).x + 3, strip(8).y);
  await page.keyboard.up("Control");
  await expectProject(request, (p) => p.loop_region?.[0] === 8 && p.loop_region?.[1] === 16, "the verse loops");
  await shot(page, testInfo, "markers");
});

test("a marker dragged by its name moves as far as the pointer does", async ({ studio: page, request }) => {
  await request.post("/api/commands", { data: { commands: [{ type: "add_marker", beat: 8, name: "A long chorus", color: null }] } });
  await expect(page.locator(".pl-section").first()).toBeVisible();
  const box = (await page.locator("canvas.pl-ruler").boundingBox())!;
  const px = Number(await page.getByTestId("playlist-lanes").getAttribute("data-px-per-beat"));
  const y = box.y + box.height - MARKER_STRIP / 2;
  // Held by the far end of its name, two beats right of its line.
  const x = box.x + 8 * px + 2 * px;
  await page.mouse.move(x, y);
  await page.mouse.down();
  for (let i = 1; i <= 8; i++) await page.mouse.move(x + (4 * px * i) / 8, y);
  await page.mouse.up();
  await expectProject(request, (p) => p.markers[0].beat === 12, "a bar later, not a bar and two beats");
});

test("a tempo change dragged by its number moves as far as the pointer does", async ({ studio: page, request }) => {
  await request.post("/api/commands", { data: { commands: [{ type: "add_tempo_change", beat: 8, bpm: 131.25 }] } });
  const flag = page.getByTestId("tempo-lane").getByText("131.25");
  const box = (await flag.boundingBox())!;
  const px = Number(await page.getByTestId("playlist-lanes").getAttribute("data-px-per-beat"));
  const [x, y] = [box.x + box.width - 4, box.y + box.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  for (let i = 1; i <= 8; i++) await page.mouse.move(x + (4 * px * i) / 8, y);
  await page.mouse.up();
  await expectProject(request, (p) => p.tempo_changes?.[0]?.beat === 12, "a bar later");
});

test("the playhead goes along when the ruler is dragged", async ({ studio: page, request }) => {
  const box = (await page.locator("canvas.pl-ruler").boundingBox())!;
  const px = Number(await page.getByTestId("playlist-lanes").getAttribute("data-px-per-beat"));
  const at = (beat: number) => box.x + beat * px + 2;
  const y = box.y + 20;
  await page.mouse.move(at(2), y);
  await page.mouse.down();
  await page.mouse.move(at(12), y, { steps: 6 });
  await expect.poll(async () => (await (await request.get("/api/transport")).json()).position_beats as number).toBe(12);
  await page.mouse.up();
});

test("a playhead sent out of view brings the playlist with it", async ({ studio: page }) => {
  const lanes = page.getByTestId("playlist-lanes");
  const left = async () => Number(await lanes.getAttribute("data-scroll-x"));
  await page.locator(".panel.pl").focus();
  for (let i = 0; i < 20; i++) await page.keyboard.press("Control+ArrowRight");
  await expect.poll(left).toBeGreaterThan(0);
  await page.keyboard.press("Home");
  await expect.poll(left).toBe(0);
});
