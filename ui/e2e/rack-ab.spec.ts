// The device card's A/B compare: B starts as a copy of A; an edit made on B is put away when
// switching back to A (A's values return) and comes back on B; A→B copies A over B.

import type { Project } from "../src/api/types";
import { expect, expectProject, project, test } from "./fixtures";

test("device A/B compare: switch keeps each slot, A→B copies", async ({ studio: page, request }) => {
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Ab", kind: "instrument" }] } });
  const track = (await r.json()).outcomes[0].created[0] as number;
  await request.post("/api/commands", { data: { commands: [{ type: "set_instrument", track, kind: "synth.poly" }] } });
  const poly = (await expectProject(request, (p) => !!p.tracks[0].instrument)).tracks[0].instrument!.id;
  const cutoff = (p: Project) => Number(p.tracks[0].instrument!.params.cutoff ?? 3000);
  await page.locator(`[data-testid="track-header"][data-track-id="${track}"]`).click({ position: { x: 30, y: 10 } });
  await page.getByRole("tab", { name: /Device rack/ }).click();
  const ab = page.getByRole("group", { name: /A\/B compare/ });
  const slot = (s: "A" | "B") => ab.getByRole("button", { name: s, exact: true });
  await expect(slot("A")).toHaveAttribute("aria-pressed", "true");

  // A: cutoff 1000.
  await request.post("/api/commands", { data: { commands: [{ type: "set_param", device: poly, param: "cutoff", value: 1000 }] } });
  await expectProject(request, (p) => cutoff(p) === 1000, "A at 1000");
  await expect(page.locator(".rack .rack-card").first().getByRole("slider", { name: "Freq" }).first()).toHaveAttribute("aria-valuenow", /^1000/);

  // To B: starts as A. Edit B to 6000.
  await slot("B").click();
  await expect(slot("B")).toHaveAttribute("aria-pressed", "true");
  expect(cutoff(await project(request))).toBe(1000);
  await request.post("/api/commands", { data: { commands: [{ type: "set_param", device: poly, param: "cutoff", value: 6000 }] } });
  await expectProject(request, (p) => cutoff(p) === 6000, "B at 6000");
  await expect(page.locator(".rack .rack-card").first().getByRole("slider", { name: "Freq" }).first()).toHaveAttribute("aria-valuenow", /^6000/);

  // Back to A: 1000 again; to B: 6000 again.
  await slot("A").click();
  await expectProject(request, (p) => cutoff(p) === 1000, "A's 1000 back");
  await slot("B").click();
  await expectProject(request, (p) => cutoff(p) === 6000, "B's 6000 back");

  // A→B while on B: B becomes A (1000), applied at once.
  await ab.getByTitle("Copy A→B").click();
  await expectProject(request, (p) => cutoff(p) === 1000, "B is a copy of A");
  await slot("A").click();
  await expectProject(request, (p) => cutoff(p) === 1000, "A unchanged");
});
