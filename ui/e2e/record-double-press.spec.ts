import { addTrackFromUi, expect, expectProject, test } from "./fixtures";

// Ctrl+R twice in quick succession: the second press used to go out while the first start was
// still on its way, so it sent another start (refused) and the studio kept recording.
test("a quick Ctrl+R, Ctrl+R starts and stops a recording", async ({ studio: page, request }) => {
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Keys", kind: "instrument" }] } });
  const track = (await r.json()).outcomes[0].created[0] as number;
  await request.post("/api/commands", { data: { commands: [{ type: "set_track_armed", track, armed: true }] } });
  const rec = page.locator(".tp").getByTestId("record");
  await expect(rec).toHaveAttribute("title", /^Record on 1 armed track/);
  await page.locator("body").click({ position: { x: 800, y: 300 } });
  for (let i = 0; i < 3; i++) {
    await page.keyboard.press("Control+r");
    await page.keyboard.press("Control+r");
    await expect.poll(async () => (await (await request.get("/api/io")).json()).state, { message: `round ${i}` }).toBe("idle");
    await expect(rec).toHaveAttribute("aria-pressed", "false");
    await expect.poll(async () => (await (await request.get("/api/transport")).json()).playing).toBe(false);
  }
});

test("recording with nothing armed offers to arm the selected track, and then records", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  await page.keyboard.press("Control+r");
  await page.getByRole("button", { name: /^Arm .* and record$/ }).click();
  await expectProject(request, (p) => p.tracks[0].armed, "the track is armed");
  await expect(page.getByTestId("recording-block")).toBeVisible();
  await page.keyboard.press("Control+r");
  await expect(page.getByTestId("recording-block")).toBeHidden();
});
