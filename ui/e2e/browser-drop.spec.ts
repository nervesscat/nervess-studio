// Dragging from the browser onto the playlist: an effect onto a track's lane lands on that
// track, an instrument onto a track replaces its instrument, an effect below the tracks goes
// to the master, and none of it adds tracks.

import { addTrackFromUi, expect, expectProject, lanesAt, project, test } from "./fixtures";

test("browser drops: effect onto a track, instrument onto a track, effect onto the master", async ({ studio: page, request }) => {
  const a = await addTrackFromUi(page, request);
  const b = await addTrackFromUi(page, request);
  const row = (name: string) => page.locator(".br-row.br-device", { hasText: name }).first();

  // The delay onto the second track's lane.
  {
    const { lanes, position } = await lanesAt(page, 2, 1);
    await row("Delay").dragTo(lanes, { targetPosition: position });
  }
  let p = await expectProject(request, (p) => p.tracks.find((t) => t.id === b.id)!.bus.effects.some((d) => d.kind === "fx.delay"), "delay on track 2");
  expect(p.tracks.find((t) => t.id === a.id)!.bus.effects).toHaveLength(0);
  expect(p.tracks).toHaveLength(2);

  // The organ onto the first track: its instrument becomes an organ.
  {
    const { lanes, position } = await lanesAt(page, 6, 0);
    await row("Organ").dragTo(lanes, { targetPosition: position });
  }
  p = await expectProject(request, (p) => p.tracks.find((t) => t.id === a.id)!.instrument?.kind === "synth.organ", "organ on track 1");
  expect(p.tracks).toHaveLength(2);

  // An effect dropped below the last track goes onto the master.
  {
    const { lanes, position } = await lanesAt(page, 2, 4);
    await row("Drive").dragTo(lanes, { targetPosition: position });
  }
  p = await expectProject(request, (p) => p.master.effects.some((d) => d.kind === "fx.drive"), "drive on the master");
  expect((await project(request)).tracks).toHaveLength(2);
});
