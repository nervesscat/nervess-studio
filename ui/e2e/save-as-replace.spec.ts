// Save as onto the name of another saved project asks before replacing it: declining keeps
// that project's file as it was, accepting replaces it. Saving the open project under its
// own name does not ask.

import { addTrackFromUi, answerNext, expect, expectProject, test } from "./fixtures";

test("save as asks before replacing another project's file", async ({ studio: page, request }) => {
  const name = `replace me ${Date.now()}`;
  const dialog = page.locator(".fd");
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
  await addTrackFromUi(page, request);
  await saveAs(name);
  await expectProject(request, (p) => p.file?.dirty === false && p.tracks.length === 2, "saved over its own file");
  await expect(page.getByTestId("ask")).toHaveCount(0);

  // Project 2 (new, empty but for a track): Save as the same name, decline.
  await page.getByRole("menubar").getByRole("menuitem", { name: "File" }).click();
  await page.locator(".cm-label", { hasText: /^New project$/ }).click();
  await expectProject(request, (p) => p.tracks.length === 0 && p.file?.path === null, "new project");
  await addTrackFromUi(page, request);
  const asked = answerNext(page, false);
  await saveAs(name);
  expect(await asked).toContain("Replace");
  await expect(dialog).toBeVisible();
  let p = await expectProject(request, () => true);
  expect(p.file?.path).toBeNull();

  // Accepting replaces it: opening the file gives this project's one track.
  const accepted = answerNext(page, true);
  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  await accepted;
  p = await expectProject(request, (p) => p.file?.path === path && p.file.dirty === false, "replaced");
  const opened = await request.post("/api/files/open", { data: { path } });
  expect(opened.ok()).toBe(true);
  p = await expectProject(request, (p) => p.tracks.length === 1, "the file holds project 2");
});
