import { expect, test } from "./fixtures";

// The Devices list holds every factory preset (about a thousand rows). Only a window of them is
// in the page, with spacers for the rest: the scroll height is that of the whole list, and
// scrolling or searching brings any preset in.
test("the presets list renders a window of rows and scrolls through all of them", async ({ studio: page }) => {
  await page.getByRole("tab", { name: /Presets/ }).click();
  const list = page.locator(".ps-list");
  const count = Number(await page.locator(".ps-bar .ps-count").textContent());
  expect(count).toBeGreaterThan(200);
  const rows = list.locator(".ps-row");
  await expect(rows.first()).toBeVisible();
  expect(await rows.count()).toBeLessThan(120);
  // The spacers keep the full height (20 px a row).
  expect(await list.evaluate((el) => el.scrollHeight)).toBeGreaterThanOrEqual(count * 20);

  await list.evaluate((el) => (el.scrollTop = el.scrollHeight));
  const last = rows.last();
  await expect(last).toBeInViewport();
  const lastName = await last.locator(".ps-name").textContent();
  expect(lastName).toBeTruthy();

  // Back to the top, then a search finds that last one.
  await list.evaluate((el) => (el.scrollTop = 0));
  await page.getByRole("searchbox", { name: "Search presets" }).fill(lastName!);
  await expect(list.locator(".ps-row .ps-name", { hasText: lastName! }).first()).toBeVisible();
});
