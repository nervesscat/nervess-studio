import { expect, shot, test } from "./fixtures";

test("switches the colour theme from the palette and keeps it in the UI prefs", async ({ studio: page }, testInfo) => {
  const theme = () => page.evaluate(() => document.documentElement.dataset.theme ?? "graphite");
  const bg = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  const dark = await bg();
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+k");
  await page.keyboard.type("Theme: Daylight");
  await page.keyboard.press("Enter");
  await expect.poll(theme).toBe("daylight");
  expect(await bg()).not.toBe(dark);
  await shot(page, testInfo, "daylight");

  // Kept with the layout prefs (the fixture resets those on every load, so read them back).
  const saved = await page.evaluate(() => JSON.parse(localStorage.getItem("nervess.ui.v1") ?? "{}").theme);
  expect(saved).toBe("daylight");
  // Ctrl+Alt+T steps on through the list and wraps to Graphite.
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+Alt+T");
  await expect.poll(theme).toBe("graphite");
});
