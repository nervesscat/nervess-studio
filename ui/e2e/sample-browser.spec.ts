// The browser's Samples tab: the built-in library (generated on first run) is listed with its
// tempo and key columns, search narrows it, a favourite shows up under ★, and a double-click
// places a loop on a new audio track at the playhead.

import { expect, expectProject, test } from "./fixtures";

test("sample browser: library, search, favourites and placing a loop", async ({ studio: page, request }) => {
  test.setTimeout(120_000);
  await page.getByTestId("browser-tab-samples").click();
  const browser = page.getByTestId("sample-browser");
  // The library is rendered on the server's first run; wait for it to be indexed.
  await expect
    .poll(async () => (await (await request.get("/api/browser/status")).json()).files as number, { timeout: 90_000 })
    .toBeGreaterThan(100);

  const search = browser.getByPlaceholder("Search samples, tags, keys");
  await search.fill("house beat 128");
  const row = browser.locator(".sb-row", { hasText: "House Beat 128" }).first();
  await expect(row).toBeVisible({ timeout: 10_000 });
  await expect(row.locator(".sb-bpm")).toHaveText("128");

  await row.locator(".sb-fav").click();
  await browser.locator(".sb-place[title=Favourites]").click();
  await expect(browser.locator(".sb-row", { hasText: "House Beat 128" })).toBeVisible();

  await browser.locator(".sb-row", { hasText: "House Beat 128" }).dblclick();
  const p = await expectProject(request, (p) => p.clips.some((c) => c.name === "House Beat 128"), "the loop is placed");
  expect(p.tracks.some((t) => t.kind === "audio")).toBe(true);
});

test("while the samples are on their way the list says so, not that there are none", async ({ studio: page }) => {
  let answer = () => {};
  const held = new Promise<void>((r) => (answer = r));
  await page.route(/\/api\/browser\/search/, async (r) => {
    await held;
    await r.continue();
  });
  await page.getByTestId("browser-tab-samples").click();
  await expect(page.locator(".sb-list").getByText("Loading…")).toBeVisible();
  await expect(page.getByText("No samples here yet.")).toHaveCount(0);
  answer();
  await expect(page.locator(".sb-list").getByText("Loading…")).toHaveCount(0);
});
