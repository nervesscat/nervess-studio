// The menu bar: Alt+letter opens a menu, the arrows move along the bar, Escape closes it, and
// an item runs the shortcut it names (with the key in effect shown beside it).

import { expect, test } from "./fixtures";

test("menu bar: Alt+letter, arrows along the bar, and items that run their shortcut", async ({ studio: page }) => {
  const bar = page.getByRole("menubar", { name: "Main menu" });
  const open = (name: string) => bar.getByRole("menuitem", { name });

  // Alt+V opens View; ArrowRight moves to Insert, ArrowLeft back; Escape closes.
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Alt+V");
  await expect(open("View")).toHaveAttribute("aria-expanded", "true");
  await expect(page.locator(".cm-item", { hasText: "Mixer" })).toContainText("F9");
  await page.keyboard.press("ArrowRight");
  await expect(open("Insert")).toHaveAttribute("aria-expanded", "true");
  await expect(page.locator(".cm-label", { hasText: /^Instrument track$/ })).toBeVisible();
  await page.keyboard.press("ArrowLeft");
  await expect(open("View")).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("Escape");
  await expect(page.locator(".cm-panel")).toHaveCount(0);

  // View → Mixer shows the mixer tab, as F9 does.
  await open("View").click();
  await page.locator(".cm-label", { hasText: /^Mixer$/ }).click();
  await expect(page.locator(".tab.active")).toHaveText(/Mixer/);

  // Hovering another title while one is open switches menus.
  await open("Edit").click();
  await open("Transport").hover();
  await expect(open("Transport")).toHaveAttribute("aria-expanded", "true");
  await expect(page.locator(".cm-label", { hasText: /^Play$/ })).toBeVisible();
  await page.keyboard.press("Escape");
});
