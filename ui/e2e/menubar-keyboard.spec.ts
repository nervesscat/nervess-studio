// Alt alone focuses the menu bar; the arrows move along it, Enter opens a menu, Escape goes
// back to where focus was.

import { expect, test } from "./fixtures";

test("menu bar: Alt alone focuses it, arrows move, Enter opens, Escape returns", async ({ studio: page }) => {
  const bar = page.getByRole("menubar", { name: "Main menu" });
  const focused = () => page.evaluate(() => document.activeElement?.textContent ?? "");
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Alt");
  await expect.poll(focused).toBe("File");
  await page.keyboard.press("ArrowRight");
  await expect.poll(focused).toBe("Edit");
  await page.keyboard.press("Enter");
  await expect(bar.getByRole("menuitem", { name: "Edit" })).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("Escape");
  await expect(page.locator(".cm-panel")).toHaveCount(0);
  // Escape on the bar itself: back to the playlist.
  await bar.getByRole("menuitem", { name: "Edit" }).focus();
  await page.keyboard.press("Escape");
  await expect.poll(() => page.evaluate(() => !!document.activeElement?.closest(".menubar"))).toBe(false);
});
