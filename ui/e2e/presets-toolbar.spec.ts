import { expect, test } from "./fixtures";

// The Devices / Chains / Templates switch borrowed the device-face caption: "Preset type" was
// drawn under it, doubling the toolbar's height for a label nobody needs to read.
test("the presets toolbar names its tabs for screen readers without a caption", async ({ studio: page }) => {
  await page.getByRole("tab", { name: /Presets/ }).click();
  const tabs = page.getByRole("radiogroup", { name: "Preset type" });
  await expect(tabs.getByRole("radio", { name: "Devices" })).toBeVisible();
  await expect(page.locator(".w-param-label", { hasText: "Preset type" })).toHaveCount(0);
});
