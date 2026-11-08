import { expect, expectProject, shot, test } from "./fixtures";

// The arranger lane under the ruler: sections (marker to marker) as blocks.
test("drags a section into a new place, duplicates and deletes one", async ({ studio: page, request }, testInfo) => {
  const exec = async (commands: object[]) => (await (await request.post("/api/commands", { data: { commands } })).json()).outcomes;
  const track = (await exec([{ type: "add_track", name: "Keys", kind: "instrument", color: null, index: null }]))[0].created[0];
  // Three 2-bar sections, each with one clip of its own.
  await exec([
    { type: "add_midi_clip", track, start: 0, length: 8, name: "A" },
    { type: "add_midi_clip", track, start: 8, length: 8, name: "B" },
    { type: "add_midi_clip", track, start: 16, length: 8, name: "C" },
    { type: "add_marker", beat: 0, name: "Intro", color: null },
    { type: "add_marker", beat: 8, name: "Verse", color: null },
    { type: "add_marker", beat: 16, name: "Chorus", color: null },
  ]);
  const lane = page.getByTestId("arranger-lane");
  const chorus = lane.locator('[data-section="Chorus"]');
  await expect(chorus).toBeVisible();
  const verse = (await lane.locator('[data-section="Verse"]').boundingBox())!;
  const box = (await chorus.boundingBox())!;

  // Drag the chorus by its left edge onto the verse's start: it plays second now.
  const y = box.y + box.height / 2;
  await page.mouse.move(box.x + 3, y);
  await page.mouse.down();
  await page.mouse.move(box.x - 40, y, { steps: 4 });
  await page.mouse.move(verse.x + 3, y, { steps: 4 });
  await expect(lane.locator(".pl-section-slot")).toBeVisible();
  await page.mouse.up();
  await expectProject(
    request,
    (p) =>
      p.markers.map((m) => `${m.name}@${m.beat}`).join() === "Intro@0,Chorus@8,Verse@16" &&
      p.clips.find((c) => c.name === "C")?.start === 8 &&
      p.clips.find((c) => c.name === "B")?.start === 16,
    "the chorus and its clip moved before the verse",
  );

  // Right-click the intro: duplicate it (the song after it moves on by 2 bars).
  await lane.locator('[data-section="Intro"]').click({ button: "right" });
  await page.getByText("Duplicate “Intro”").click();
  await expectProject(
    request,
    (p) => p.markers.map((m) => m.name).join() === "Intro,Intro,Chorus,Verse" && p.clips.length === 4,
  );

  // Delete the last section with its time.
  await lane.locator('[data-section="Verse"]').click({ button: "right" });
  await page.getByText("Delete section and its time").click();
  await expectProject(request, (p) => p.markers.map((m) => m.name).join() === "Intro,Intro,Chorus" && p.clips.length === 3);
  // Insert an empty section before the chorus: it opens as long as the chorus, with its marker.
  const before = (await (await request.get("/api/project")).json()) as { markers: { name: string; beat: number }[] };
  const chorusAt = before.markers.find((m) => m.name === "Chorus")!.beat;
  page.once("dialog", (d) => void d.accept("Break"));
  await lane.locator('[data-section="Chorus"]').click({ button: "right" });
  await page.getByText("Insert empty section before").click();
  await expectProject(
    request,
    (p) =>
      p.markers.map((m) => m.name).join() === "Intro,Intro,Break,Chorus" &&
      p.markers.find((m) => m.name === "Break")!.beat === chorusAt &&
      p.markers.find((m) => m.name === "Chorus")!.beat === chorusAt + 8,
  );
  await shot(page, testInfo, "arranger");
});
