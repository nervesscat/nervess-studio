// Presets in the browser: searching finds a preset by name; double-clicking it adds its device
// with the preset's values; double-clicking another preset of the same kind while that device
// is selected applies it in place (same device); dragging a preset onto a track's lane adds
// it there.

import { addTrackFromUi, expect, expectProject, lanesAt, project, test } from "./fixtures";

interface Info {
  kind: string;
  presets?: { name: string; params: Record<string, number> }[];
}

test("browser presets: search, double-click adds, applies in place, drag onto a track", async ({ studio: page, request }) => {
  const devices = (await (await request.get("/api/devices")).json()) as Info[];
  const organ = devices.find((d) => d.kind === "synth.organ")!;
  expect(organ.presets!.length).toBeGreaterThan(2);
  const [p1, p2, p3] = organ.presets!;
  const matches = (params: Record<string, number>, preset: Record<string, number>) =>
    Object.entries(preset).every(([k, v]) => Math.abs(Number(params[k]) - v) < 1e-3 * Math.max(1, Math.abs(v)));

  // A track without an instrument, selected: the preset's organ goes onto it.
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "A", kind: "instrument" }] } });
  const a = { id: (await r.json()).outcomes[0].created[0] as number };
  await page.locator(`[data-testid="track-header"][data-track-id="${a.id}"]`).click({ position: { x: 30, y: 10 } });
  const search = page.getByPlaceholder("Search devices and presets");
  const presetRow = (name: string) => page.locator(".br-row.br-preset", { hasText: name }).first();

  // Search the first preset by name; double-click: an organ with its values on A.
  await search.fill(p1.name);
  await expect(presetRow(p1.name)).toBeVisible();
  await presetRow(p1.name).dblclick();
  // (The device and its preset's values may land as two updates: wait for both.)
  let p = await expectProject(
    request,
    (p) => p.tracks[0].instrument?.kind === "synth.organ" && matches(p.tracks[0].instrument.params, p1.params),
    `an organ with ${p1.name}'s values on A`,
  );
  const organId = p.tracks[0].instrument!.id;

  // With the organ selected in the rack, another organ preset applies to it in place.
  await page.getByRole("tab", { name: /Device rack/ }).click();
  await page.locator(".rack .rack-card").first().locator(".rack-card-name").click();
  await search.fill(p2.name);
  await presetRow(p2.name).dblclick();
  p = await expectProject(request, (p) => matches(p.tracks[0].instrument!.params, p2.params), `${p2.name} applied in place`);
  expect(p.tracks[0].instrument!.id).toBe(organId);
  expect(p.tracks).toHaveLength(1);

  // A second track; the third preset dragged onto its lane.
  const b = await addTrackFromUi(page, request);
  await search.fill(p3.name);
  const { lanes, position } = await lanesAt(page, 2, 1);
  await presetRow(p3.name).dragTo(lanes, { targetPosition: position });
  p = await expectProject(request, (p) => {
    const i = p.tracks.find((t) => t.id === b.id)!.instrument;
    return i?.kind === "synth.organ" && matches(i.params, p3.params);
  }, `an organ with ${p3.name}'s values on B`);
  expect((await project(request)).tracks.find((t) => t.id === a.id)!.instrument!.id).toBe(organId);
});
