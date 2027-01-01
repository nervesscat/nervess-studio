import { test as base } from "@playwright/test";
import { addTrackFromUi, expect, expectProject, shot, test as studioTest } from "./fixtures";

// The fixture opens a tall editor area; a first-time user gets the default one, and a laptop
// screen is short. There the mixer used to squash every strip's name to a few pixels.
for (const viewport of [
  { width: 1600, height: 1000 },
  { width: 1366, height: 768 },
]) {
  base(`mixer strips keep their names readable at ${viewport.width}x${viewport.height}`, async ({ page, request }, testInfo) => {
    await page.setViewportSize(viewport);
    expect((await request.post("/api/files/new", { data: {} })).ok()).toBe(true);
    await page.addInitScript(() => {
      localStorage.removeItem("nervess.ui.v1");
      localStorage.setItem("nervess.welcome.seen", "1");
    });
    await page.goto("/");
    await expect(page.getByRole("button", { name: "+ Track" })).toBeVisible();
    await expect(page.getByText("Loading devices…")).toHaveCount(0);
    await addTrackFromUi(page, request);
    await page.getByRole("tab", { name: /Mixer/ }).click();
    await page.getByRole("button", { name: "+ Return" }).click();
    await expectProject(request, (p) => p.tracks.length === 2);

    const names = page.locator(".mx-name");
    await expect(names).toHaveCount(3); // track, return, master
    for (const box of await names.all()) {
      const { client, scroll } = await box.evaluate((e) => ({ client: e.clientHeight, scroll: e.scrollHeight }));
      expect(client, `"${await box.innerText()}" is not squashed`).toBeGreaterThanOrEqual(scroll);
    }
    // Every strip's fader is there without scrolling, its handle and its value too.
    for (const part of [".mx-fader .w-fader-thumb", ".mx-fader .w-fader-readout"])
      for (const el of await page.locator(part).all()) await expect(el).toBeInViewport({ ratio: 0.9 });
    await shot(page, testInfo, "mixer");
  });
}

studioTest("in a short mixer the master's inserts come along, and every strip keeps its name", async ({ studio: page, request }) => {
  await request.post("/api/commands", {
    data: { commands: [{ type: "add_track", name: "Keys", kind: "instrument" }, { type: "add_effect", track: null, kind: "fx.limiter", name: null, index: null }] },
  });
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.addInitScript(() => localStorage.setItem("nervess.ui.v1", JSON.stringify({ bottomOpen: true, bottomTab: "mixer" })));
  await page.reload();
  const insert = page.locator(".mx-strip.is-master .mx-insert").first();
  await expect(insert).not.toBeInViewport();
  await page.locator(".mx-tracks").hover({ position: { x: 300, y: 100 } });
  await page.mouse.wheel(0, 200);
  await expect(insert).toBeInViewport();
  for (const name of await page.locator(".mx-name").all()) await expect(name).toBeInViewport({ ratio: 0.9 });
});
