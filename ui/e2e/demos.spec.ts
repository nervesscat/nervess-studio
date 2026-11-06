import { expect, expectProject, shot, test } from "./fixtures";

// A first-time user's first move: File ▸ Open, pick a demo song, play it. Before, the dialog only
// took a typed path, and nothing said where the demos were.
test("the Open dialog lists the demo songs and opens one unsaved", async ({ studio: page, request }, testInfo) => {
  await page.getByRole("menubar").getByRole("menuitem", { name: "File" }).click();
  await page.locator(".cm-label", { hasText: /^Open project…$/ }).click();
  const demos = page.getByRole("group", { name: "Demo songs" });
  await expect(demos.getByRole("button")).toHaveCount(6);
  await shot(page, testInfo, "open-dialog");

  await demos.getByRole("button", { name: /Neon Drive/ }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const p = await expectProject(request, (p) => p.name === "Neon Drive" && p.tracks.length > 3, "the demo is open");
  expect(p.clips.length).toBeGreaterThan(10);
  const file = await (await request.get("/api/files/current")).json();
  expect(file.path, "the demo opens without a file").toBeNull();
  expect(file.dirty).toBe(false);

  // It plays.
  await page.keyboard.press("Space");
  await expect.poll(async () => (await (await request.get("/api/transport")).json()).position_beats).toBeGreaterThan(0.5);
  await page.keyboard.press("Space");

  // Save asks where to keep the copy instead of writing over the demo.
  await page.keyboard.press("Control+s");
  await expect(page.getByRole("dialog")).toContainText("Save project as");
});
