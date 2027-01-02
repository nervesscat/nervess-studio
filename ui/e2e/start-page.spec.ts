// The start page, opened from File: Close leaves the project as it was; a template starts a new song.
// (It opens by itself only for a person, never under browser automation, so the test opens it.)

import { expect, expectProject, test } from "./fixtures";

test("the start page: Close leaves the project alone, and a template starts a new song", async ({ studio: page, request }) => {
  const menubar = page.getByRole("menubar", { name: "Main menu" });
  const start = page.getByRole("dialog", { name: "Start page" });
  const openStartPage = async () => {
    await menubar.getByRole("menuitem", { name: "File" }).click();
    await page.locator(".cm-label", { hasText: "Start page…" }).click();
    await expect(start).toBeVisible();
  };

  await openStartPage();
  await expect(start.getByRole("heading", { name: "Recent" })).toBeVisible();
  await expect(start.getByRole("heading", { name: "New" })).toBeVisible();

  // Close: the page goes and the (empty) project stays as it was.
  await start.locator(".fd-foot").getByRole("button", { name: "Close" }).click();
  await expect(start).toHaveCount(0);
  expect((await (await request.get("/api/project")).json()).tracks).toHaveLength(0);

  // Start from the first template: a new song with tracks, and the page closes.
  await openStartPage();
  await start.getByTestId("template").first().click();
  await expect(start).toHaveCount(0);
  await expectProject(request, (p) => p.tracks.length > 0, "the template song has tracks");
});
