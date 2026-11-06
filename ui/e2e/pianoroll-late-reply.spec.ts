// A late reply to Ctrl+D (add_notes) used to replace the selection with the new notes even when
// the human had chosen something else since (Ctrl+A), so the next Delete removed only part of
// what was selected. The reply is held back here so the socket's update lands first.

import type { Note, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};

test("piano roll: a late add_notes reply keeps a selection made since", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip");
  {
    const { grid, position } = await gridAt(page, 60, 0);
    await grid.click({ position });
  }
  await expectProject(request, (p) => notesOf(p).length === 1, "a note is drawn");
  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).toHaveAttribute("data-selected-count", "1");

  // Hold back the HTTP reply to add_notes; the studio still applies it and broadcasts at once.
  await page.route("**/api/commands", async (route) => {
    const body = route.request().postData() ?? "";
    const response = await route.fetch();
    if (body.includes('"add_notes"')) await new Promise((r) => setTimeout(r, 1000));
    await route.fulfill({ response });
  });

  await grid.focus();
  await page.keyboard.press("Control+d");
  await expect(grid).toHaveAttribute("data-note-count", "2");
  await page.keyboard.press("Control+a");
  await expect(grid).toHaveAttribute("data-selected-count", "2");
  // The reply arrives now; the selection stays both notes.
  await page.waitForTimeout(1300);
  await expect(grid).toHaveAttribute("data-selected-count", "2");
  await page.keyboard.press("Delete");
  await expectProject(request, (p) => notesOf(p).length === 0, "both notes are deleted");
});
