import { expect, test } from "./fixtures";

test("the meters open from their tab and with Alt+M, and every tab fits a laptop's window", async ({ studio: page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.keyboard.press("Alt+m");
  const meters = page.locator(".meters");
  await expect(meters).toBeVisible();
  await expect(meters.getByText("Integrated")).toBeVisible();
  await page.getByRole("tab", { name: /Mixer/ }).click();
  await expect(meters).toHaveCount(0);
  await page.getByRole("tab", { name: /Meters/ }).click();
  await expect(meters).toBeVisible();
  await expect(page.getByRole("tab", { name: /Routing/ })).toBeInViewport({ ratio: 1 });
});
