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
