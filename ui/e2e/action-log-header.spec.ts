import { expect, test } from "./fixtures";

// The right sidebar is narrow: its action-log header used to break "Action log" and "Logging on"
// over two lines each, with the entry count dangling under them.
for (const width of [1600, 1366]) {
  test(`the action log's header words stay on one line at ${width} wide`, async ({ studio: page }) => {
    await page.setViewportSize({ width, height: 900 });
    const title = page.locator(".alog-title");
    await expect(title.getByRole("tab", { name: "Action log" })).toBeVisible();
    for (const el of await title.locator("button, .alog-count").all()) {
      const lines = await el.evaluate((e) => {
        const r = document.createRange();
        r.selectNodeContents(e);
        return new Set([...r.getClientRects()].map((c) => Math.round(c.top))).size;
      });
      expect(lines, `"${await el.innerText()}" is on one line`).toBeLessThanOrEqual(1);
    }
  });
}
