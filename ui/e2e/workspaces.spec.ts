// Workspaces (status bar, right end): each keeps the layout it was left in; asking for the one
// showing starts it over.

import { expect, shot, test } from "./fixtures";

test("workspaces keep their layouts, and the one showing starts over when asked again", async ({ studio: page }, testInfo) => {
  const ws = page.getByRole("radiogroup", { name: "Workspace" });
  const browser = page.locator("aside.side-pane-left");
  const activeTab = page.locator(".tab.active");

  // Mix: the mixer tall, the side panes away.
  await ws.getByRole("radio", { name: "Mix" }).click();
  await expect(activeTab).toHaveText(/Mixer/);
  await expect(browser).toHaveCount(0);
  // In Mix, bring the browser back (F8).
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("F8");
  await expect(browser).toHaveCount(1);
  await shot(page, testInfo, "mix-with-browser");

  // Arrange (where the studio started): back as it was left, the piano roll under the playlist.
  await ws.getByRole("radio", { name: "Arrange" }).click();
  await expect(ws.getByRole("radio", { name: "Arrange" })).toHaveAttribute("aria-checked", "true");
  await expect(activeTab).toHaveText(/Piano roll/);
  // Arrange again: its default, the editors away.
  await ws.getByRole("radio", { name: "Arrange" }).click();
  await expect(page.locator(".bottom-area.collapsed")).toHaveCount(1);

  // Back to Mix: as it was left, browser included.
  await ws.getByRole("radio", { name: "Mix" }).click();
  await expect(activeTab).toHaveText(/Mixer/);
  await expect(browser).toHaveCount(1);

  // Mix again: its default, without the browser.
  await ws.getByRole("radio", { name: "Mix" }).click();
  await expect(browser).toHaveCount(0);
});
