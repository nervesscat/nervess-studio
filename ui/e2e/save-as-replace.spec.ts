// Save as onto the name of another saved project asks before replacing it: declining keeps
// that project's file as it was, accepting replaces it. Saving the open project under its
// own name does not ask.

import { addTrackFromUi, expect, expectProject, test } from "./fixtures";

test("save as asks before replacing another project's file", async ({ studio: page, request }) => {
  const name = `replace me ${Date.now()}`;
  const dialog = page.getByRole("dialog");
  const saveAs = async (as: string) => {
    await page.locator(".panel.pl").focus();
    await page.keyboard.press("Control+Shift+s");
    await expect(dialog).toContainText("Save project as");
    await dialog.getByRole("textbox").fill(as);
    await dialog.getByRole("button", { name: "Save", exact: true }).click();
  };

  // Project 1: one track, saved under the name. Saving it again under it does not ask.
  await addTrackFromUi(page, request);
  await saveAs(name);
  const path = (await expectProject(request, (p) => p.file?.dirty === false && !!p.file.path, "saved")).file!.path!;
  let asked = 0;
  page.on("dialog", () => asked++);
  await addTrackFromUi(page, request);
  await saveAs(name);
  await expectProject(request, (p) => p.file?.dirty === false && p.tracks.length === 2, "saved over its own file");
  expect(asked).toBe(0);

  // Project 2 (new, empty but for a track): Save as the same name, decline.
  await page.getByRole("menubar").getByRole("menuitem", { name: "File" }).click();
  await page.locator(".cm-label", { hasText: /^New project$/ }).click();
  await expectProject(request, (p) => p.tracks.length === 0 && p.file?.path === null, "new project");
  await addTrackFromUi(page, request);
  page.removeAllListeners("dialog");
  let message = "";
  page.once("dialog", (d) => {
    message = d.message();
    void d.dismiss();
  });
  await saveAs(name);
  await expect.poll(() => message).toContain("Replace it?");
  await expect(dialog).toBeVisible();
  let p = await expectProject(request, () => true);
  expect(p.file?.path).toBeNull();

  // Accepting replaces it: opening the file gives this project's one track.
  page.once("dialog", (d) => void d.accept());
  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  p = await expectProject(request, (p) => p.file?.path === path && p.file.dirty === false, "replaced");
  const opened = await request.post("/api/files/open", { data: { path } });
  expect(opened.ok()).toBe(true);
  p = await expectProject(request, (p) => p.tracks.length === 1, "the file holds project 2");
});
