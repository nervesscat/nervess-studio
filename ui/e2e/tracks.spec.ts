import { addTrackFromUi, expect, expectProject, shot, test } from "./fixtures";

test("adds a track, then a synth on it from the browser", async ({ studio: page, request }, testInfo) => {
  const track = await addTrackFromUi(page, request);
  expect(track).toMatchObject({ name: "Track 1", kind: "instrument", instrument: null });
  const header = page.locator(`[data-testid="track-header"][data-track-id="${track.id}"]`);
  await expect(header).toContainText("No instrument");

  // The new track is selected: double-clicking an instrument puts it there.
  await page.locator(".br-row.br-device").filter({ has: page.getByText("Poly", { exact: true }) }).dblclick();
  const p = await expectProject(request, (p) => p.tracks[0].instrument?.kind === "synth.poly", "Poly on the track");
  expect(p.tracks).toHaveLength(1);
  await expect(header).not.toContainText("No instrument");
  await expect(header).toContainText(/poly/i);
  await shot(page, testInfo, "track-with-poly");
});

test("search and Enter adds an instrument on a new track", async ({ studio: page, request }, testInfo) => {
  const search = page.getByPlaceholder("Search devices and presets");
  await search.fill("fm4");
  await search.press("Enter");
  const p = await expectProject(request, (p) => p.tracks.length === 1 && p.tracks[0].instrument?.kind === "synth.fm4");
  expect(p.tracks[0].name).toBe("FM4");
  await expect(page.locator('[data-testid="track-header"]')).toHaveCount(1);
  await shot(page, testInfo, "fm4-track");
});

test("drags a synth from the browser onto the playlist", async ({ studio: page, request }) => {
  await page.locator(".br-row.br-device", { hasText: "Organ" }).dragTo(page.getByTestId("playlist-lanes"));
  await expectProject(request, (p) => p.tracks.length === 1 && p.tracks[0].instrument?.kind === "synth.organ");
});

test("Tab onto a track below the edge scrolls its lane along", async ({ studio: page, request }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  const commands = Array.from({ length: 8 }, (_, i) => ({ type: "add_track", name: `T${i + 1}`, kind: "instrument" }));
  await request.post("/api/commands", { data: { commands } });
  const headers = page.locator('[data-testid="track-header"]');
  await expect(headers).toHaveCount(8);
  await headers.nth(7).getByRole("button", { name: "M", exact: true }).focus();
  const lanes = page.getByTestId("playlist-lanes");
  await expect.poll(async () => Number(await lanes.getAttribute("data-scroll-y"))).toBeGreaterThan(0);
  // The header sits on its own row: eight rows down, less what is scrolled.
  const scrolled = Number(await lanes.getAttribute("data-scroll-y"));
  const rowH = Number(await lanes.getAttribute("data-track-h"));
  const top = (await headers.nth(7).boundingBox())!.y - (await lanes.boundingBox())!.y;
  expect(Math.abs(top - (7 * rowH - scrolled))).toBeLessThan(3);
});
