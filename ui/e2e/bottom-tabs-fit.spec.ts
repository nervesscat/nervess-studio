import { expect, test } from "./fixtures";

// A 1280 px laptop: the editor tabs used to break their names over two lines.
for (const viewport of [
  { width: 1280, height: 720 },
  { width: 1366, height: 768 },
]) {
  test(`the editor tabs keep their names on one line at ${viewport.width}x${viewport.height}`, async ({ studio: page }) => {
    await page.setViewportSize(viewport);
    const tabs = page.locator(".tabbar").getByRole("tab");
    await expect(tabs.first()).toBeVisible();
    for (const tab of await tabs.all()) {
      const { height, bar } = await tab.evaluate((e) => ({ height: e.getBoundingClientRect().height, bar: e.parentElement!.getBoundingClientRect().height }));
      expect(height, `${await tab.innerText()} is one row high`).toBeLessThanOrEqual(bar);
      const label = (await tab.innerText()).split("\n")[0];
      const lines = await tab.evaluate((e) => {
        const text = [...e.childNodes].find((n) => n.nodeType === Node.TEXT_NODE && n.textContent!.trim()) ?? e.firstChild!;
        const r = document.createRange();
        r.selectNodeContents(text);
        return new Set([...r.getClientRects()].map((c) => Math.round(c.top))).size;
      });
      expect(lines, `"${label}" is on one line`).toBe(1);
    }
  });
}
