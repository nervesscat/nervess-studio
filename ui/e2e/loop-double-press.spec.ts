import { expect, project, test } from "./fixtures";

// Ctrl+L twice in quick succession: the second press read the loop before the first change came
// back over the socket, so both turned it on.
test("a quick Ctrl+L, Ctrl+L turns the loop on and off again", async ({ studio: page, request }) => {
  await page.locator("body").click({ position: { x: 800, y: 300 } });
  for (let i = 0; i < 3; i++) {
    await page.keyboard.press("Control+l");
    await page.keyboard.press("Control+l");
    await page.waitForTimeout(400);
    await expect.poll(async () => (await project(request)).loop_region, { message: `round ${i}` }).toBeNull();
  }
  // And a single press still turns it on.
  await page.keyboard.press("Control+l");
  await expect.poll(async () => (await project(request)).loop_region).not.toBeNull();
});
