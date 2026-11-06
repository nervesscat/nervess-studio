import { expect, expectProject, shot, test } from "./fixtures";

// Layout of the ruler (src/panels/Playlist): bar numbers, then the marker strip at its bottom.
const MARKER_STRIP = 15;

test("adds markers, jumps between them and loops a section", async ({ studio: page, request }, testInfo) => {
  const ruler = page.locator("canvas.pl-ruler");
  const lanes = page.getByTestId("playlist-lanes");
  const px = Number(await lanes.getAttribute("data-px-per-beat"));
  const box = (await ruler.boundingBox())!;
  const strip = (beat: number) => ({ x: box.x + beat * px + 1, y: box.y + box.height - MARKER_STRIP / 2 });

  // Double-click the strip: a named marker on the grid (the name comes from a prompt).
  page.once("dialog", (d) => void d.accept("Verse"));
  await page.mouse.dblclick(strip(8).x, strip(8).y);
  await expectProject(request, (p) => p.markers.length === 1 && p.markers[0].name === "Verse" && p.markers[0].beat === 8);

  // Alt+T: a marker at the playhead.
  await request.post("/api/transport", { data: { action: "seek", beats: 16 } });
  await page.locator(".panel.pl").focus();
  page.once("dialog", (d) => void d.accept("Chorus"));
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
