// The mixer's output selector and keys: route a track into a group from its strip, then nudge
// the selected track's fader with the arrow keys, one undo step per press.

import type { Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, test } from "./fixtures";

test("mixer: output selector routes into a group, Up nudges the fader", async ({ studio: page, request }) => {
  const a = await addTrackFromUi(page, request);
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Drums bus", kind: "group", color: null, index: null }] } });
  expect(r.ok()).toBe(true);
  let p = await expectProject(request, (p) => p.tracks.some((t) => t.kind === "group"), "a group track");
  const group = p.tracks.find((t) => t.kind === "group")!;
  const track = (p: Project, id: number) => p.tracks.find((t) => t.id === id)!;

  await page.getByRole("tab", { name: /Mixer/ }).click();
  const strip = (id: number) => page.locator(`[data-testid="mixer-strip"][data-track-id="${id}"]`);
  await expect(page.getByTestId("mixer-master-section")).toBeVisible();

  // A's output: the master, or the group; the group cannot feed itself.
  const output = strip(a.id).getByRole("combobox", { name: `${a.name} output` });
  await expect(output).toHaveValue("");
  await expect(strip(group.id).getByRole("combobox", { name: `${group.name} output` }).locator("option")).toHaveText(["Master"]);
  await output.selectOption({ label: group.name });
  p = await expectProject(request, (p) => track(p, a.id).group === group.id, "A goes to the group");
  await expect(output).toHaveValue(String(group.id));

  // Select A and press Up: +1 dB, then Shift+Up: +0.1 dB; each undoes on its own.
  await strip(a.id).locator(".mx-name").click();
  await page.keyboard.press("ArrowUp");
  await expectProject(request, (p) => track(p, a.id).bus.volume_db === 1, "A at +1 dB");
  await page.keyboard.press("Shift+ArrowUp");
  await expectProject(request, (p) => Math.abs(track(p, a.id).bus.volume_db - 1.1) < 1e-6, "A at +1.1 dB");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => track(p, a.id).bus.volume_db === 1, "one press undoes alone");

  // Back to the master.
  await output.selectOption({ label: "Master" });
  await expectProject(request, (p) => track(p, a.id).group == null, "A goes to the master again");
});
