// Drag-and-drop in the mixer: a strip dragged by its name past another reorders the tracks
// (the playlist follows), an insert dragged below another reorders the chain, and a
// right-click on an insert opens its menu, whose Remove effect removes it.

import type { Locator, Page } from "@playwright/test";
import type { Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, test } from "./fixtures";

/** A real pointer drag from one element's centre to a point in another, in small steps. */
async function dragBetween(page: Page, from: Locator, to: Locator, at: (b: { x: number; y: number; width: number; height: number }) => { x: number; y: number }) {
  const a = (await from.boundingBox())!;
  const b = (await to.boundingBox())!;
  const x0 = a.x + a.width / 2;
  const y0 = a.y + a.height / 2;
  const { x, y } = at(b);
  await page.mouse.move(x0, y0);
  await page.mouse.down();
  for (let i = 1; i <= 8; i++) await page.mouse.move(x0 + ((x - x0) * i) / 8, y0 + ((y - y0) * i) / 8);
  await page.mouse.up();
}

test("mixer: reorder strips and inserts by dragging, an insert's right-click menu removes it", async ({ studio: page, request }) => {
  const a = await addTrackFromUi(page, request);
  const b = await addTrackFromUi(page, request);
  const c = await addTrackFromUi(page, request);
  await request.post("/api/commands", {
    data: { commands: [
      { type: "add_effect", track: a.id, kind: "fx.delay" },
      { type: "add_effect", track: a.id, kind: "fx.drive" },
      { type: "add_effect", track: a.id, kind: "fx.chorus" },
    ] },
  });
  await page.getByRole("tab", { name: /Mixer/ }).click();
  const strip = (id: number) => page.locator(`[data-testid="mixer-strip"][data-track-id="${id}"]`);
  const order = (p: Project) => p.tracks.map((t) => t.id);

  // A's name dropped on the right half of C: A goes last.
  await dragBetween(page, strip(a.id).locator(".mx-name"), strip(c.id), (r) => ({ x: r.x + r.width * 0.8, y: r.y + r.height / 2 }));
  await expectProject(request, (p) => order(p).join() === [b.id, c.id, a.id].join(), "A moved after C");
  await expect(page.locator('[data-testid="track-header"]').last()).toHaveAttribute("data-track-id", String(a.id));

  // C's name dropped on the left half of B: C goes first.
  await dragBetween(page, strip(c.id).locator(".mx-name"), strip(b.id), (r) => ({ x: r.x + r.width * 0.2, y: r.y + r.height / 2 }));
  await expectProject(request, (p) => order(p).join() === [c.id, b.id, a.id].join(), "C moved before B");

  // A's inserts: delay, drive, chorus. Drag the delay onto the lower half of the chorus: last.
  const inserts = strip(a.id).locator(".mx-insert:not(.is-instrument)");
  await expect(inserts).toHaveCount(3);
  await dragBetween(page, inserts.nth(0), inserts.nth(2), (r) => ({ x: r.x + r.width / 2, y: r.y + r.height * 0.8 }));
  let p = await expectProject(request, (p) => p.tracks.find((t) => t.id === a.id)!.bus.effects.at(-1)!.kind === "fx.delay", "delay moved last");
  expect(p.tracks.find((t) => t.id === a.id)!.bus.effects.map((d) => d.kind)).toEqual(["fx.drive", "fx.chorus", "fx.delay"]);

  // Right-click the drive, Remove effect: removed. (The strip redraws after the studio answers.)
  await expect(inserts.nth(0)).toContainText(/drive/i);
  await inserts.nth(0).click({ button: "right" });
  await page.locator(".cm-item", { hasText: "Remove effect" }).click();
  p = await expectProject(request, (p) => p.tracks.find((t) => t.id === a.id)!.bus.effects.length === 2, "drive removed");
  expect(p.tracks.find((t) => t.id === a.id)!.bus.effects.map((d) => d.kind)).toEqual(["fx.chorus", "fx.delay"]);
});

test("mixer: double-click anywhere on a short name renames the track", async ({ studio: page, request }) => {
  await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Arp", kind: "instrument", color: null, index: null }] } });
  await page.locator(".tab", { hasText: "Mixer" }).click();
  const name = page.locator(".mx-strip .mx-name", { hasText: "Arp" });
  // The first letter, right beside the icon that opens the list of icons.
  const icon = (await name.locator(".mx-icon").boundingBox())!;
  await page.mouse.dblclick(icon.x + icon.width + 6, icon.y + icon.height / 2);
  await expect(page.locator(".mx-rename")).toHaveValue("Arp");
});
