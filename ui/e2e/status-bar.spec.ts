// The status bar's right half: save state (and saving from it), free disk, the audio format and
// buffer, DSP load and dropouts.

import { expect, expectProject, test } from "./fixtures";

test("status bar: save state follows edits and saves; disk, audio and load are shown", async ({ studio: page, request }) => {
  const bar = page.locator("footer.status-bar");
  // A new project has no file yet.
  await expect(bar.locator(".status-save")).toHaveText(/Not saved yet/);
  await expect(bar).toContainText(/Disk [\d.]+ [KMGT]?B free/);
  await expect(bar).toContainText(/48 kHz · \d+ smp · [\d.]+ ms/);
  await expect(bar).toContainText(/CPU \d+%/);
  await expect(bar).toContainText(/Xruns \d+/);

  // Saved under a name, then an edit: unsaved; clicking the state saves it again.
  const name = `status-${Date.now()}`;
  const r = await request.post("/api/files/save-as", { data: { path: name } });
  expect(r.ok()).toBe(true);
  await expect(bar.locator(".status-save")).toHaveText(/^Saved$/);
  await page.getByRole("button", { name: "+ Track" }).click();
  await expectProject(request, (p) => p.file?.dirty === true, "dirty after an edit");
  await expect(bar.locator(".status-save")).toHaveText(/Unsaved changes/);
  await bar.locator(".status-save").click();
  await expectProject(request, (p) => p.file?.dirty === false, "saved from the status bar");
  await expect(bar.locator(".status-save")).toHaveText(/^Saved$/);
});
