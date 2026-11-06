import { expect, test } from "./fixtures";

// The transport bar is the only way to the master volume from the top of the window; on a
// laptop it used to run off the right edge, taking the master knob, its meter and "?" with it.
for (const viewport of [
  { width: 1366, height: 768 },
  { width: 1280, height: 800 },
  { width: 1600, height: 1000 },
]) {
  test(`the transport fits a ${viewport.width}x${viewport.height} window`, async ({ studio: page }) => {
    await page.setViewportSize(viewport);
    const bar = page.locator(".tp");
    await expect.poll(() => bar.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0);
    for (const control of [
      page.getByTitle(/^Master volume/),
      page.getByTitle("Master level"),
      page.getByTitle("Keyboard shortcuts (F1)"),
      page.getByTitle(/Play \/ stop/),
      page.getByTitle(/^Tempo/),
    ]) {
      await expect(control.first()).toBeInViewport({ ratio: 1 });
    }
  });
}
