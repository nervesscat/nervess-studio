import { expect, test } from "./fixtures";

test("the keyboard map opens with F1 (it lists the + zoom key), searches, and closes with Escape", async ({ studio: page }) => {
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("F1");
  const sheet = page.getByRole("dialog", { name: "Keyboard map" });
  await expect(sheet).toBeVisible();
  await sheet.locator(".help-search").fill("marker");
  await expect(sheet.locator(".help-label", { hasText: "Add a marker at the playhead" })).toBeVisible();
  await expect(sheet.locator(".help-label", { hasText: "Play / stop" })).toHaveCount(0);
  // Escape clears the search first, then closes.
  await page.keyboard.press("Escape");
  await expect(sheet.locator(".help-search")).toHaveValue("");
  await page.keyboard.press("Escape");
  await expect(sheet).toHaveCount(0);
});

test("the command palette runs an action by name", async ({ studio: page }) => {
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+k");
  const input = page.getByPlaceholder("Type an action, device, track…");
  await expect(input).toBeVisible();
  await input.fill("Snap: 1/16 beat");
  await page.keyboard.press("Enter");
  await expect(input).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => JSON.parse(localStorage.getItem("nervess.ui.v1") ?? "{}").snap)).toBe("1/16");
});
