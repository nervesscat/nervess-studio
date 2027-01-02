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
    // A second row of tools makes the header taller instead of spilling over the row below.
    const { bottom, inside } = await title.evaluate((e) => ({
      bottom: e.getBoundingClientRect().bottom,
      inside: Math.max(...[...e.querySelectorAll("button")].map((b) => b.getBoundingClientRect().bottom)),
    }));
    expect(inside, "the header holds all its tools").toBeLessThanOrEqual(bottom + 0.5);
    const next = await title.evaluate((e) => (e.nextElementSibling as HTMLElement).getBoundingClientRect().top);
    expect(next, "the row below starts under the header").toBeGreaterThanOrEqual(bottom - 0.5);
  });
}

test("while the log is being read, neither it nor the agent panel calls it empty", async ({ studio: page }) => {
  let answer = () => {};
  const held = new Promise<void>((done) => (answer = done));
  await page.route("**/api/actions?**", async (route) => {
    await held;
    await route.continue().catch(() => {});
  });
  await page.reload();
  await expect(page.getByText("Reading the log…")).toHaveCount(2);
  await expect(page.getByText(/No actions yet|No agent has acted yet/)).toHaveCount(0);
  answer();
  await expect(page.getByText("No agent has acted yet.")).toBeVisible();
});
