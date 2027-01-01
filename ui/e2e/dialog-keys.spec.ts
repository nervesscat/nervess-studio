import { expect, expectProject, test } from "./fixtures";

// The export dialog did not take the focus: Delete went to the playlist behind it and deleted the
// selected clips, and Escape went to the piano roll instead of closing the dialog.
test("with a dialog open, keys stay in it and go back to the panel after it", async ({ studio: page, request }) => {
  const { outcomes } = await (await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Lead", kind: "instrument" }] } })).json();
  await request.post("/api/commands", { data: { commands: [{ type: "add_midi_clip", track: outcomes[0].created[0], start: 0, length: 4 }] } });
  await expectProject(request, (p) => p.clips.length === 1, "one clip");
  const playlist = page.locator(".panel.pl");
  await playlist.focus();
  await page.keyboard.press("Control+a");
  await expect(playlist).toContainText("1 selected", { ignoreCase: true });

  await page.keyboard.press("Control+Shift+e");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeFocused();
  await page.keyboard.press("Delete");
  await page.keyboard.press("Shift+Tab");
  await expect(dialog.getByRole("button", { name: "Export", exact: true })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(dialog.getByRole("button", { name: "Close" }).first()).toBeFocused();
  await expectProject(request, (p) => p.clips.length === 1, "the clip is still there");

  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(playlist).toBeFocused();
  await page.keyboard.press("Delete");
  await expectProject(request, (p) => p.clips.length === 0, "Delete is the playlist's again");
});
