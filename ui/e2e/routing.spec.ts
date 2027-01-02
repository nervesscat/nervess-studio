// The routing table: a send's level typed into its cell, with the mouse and with the keyboard.
import { expect, expectProject, test } from "./fixtures";

test("a send's level is typed in the routing table", async ({ studio: page, request }) => {
  const send = (...commands: object[]) => request.post("/api/commands", { data: { commands } }).then((r) => r.json());
  const track = (await send({ type: "add_track", name: "Keys", kind: "instrument" })).outcomes[0].created[0] as number;
  const ret = (await send({ type: "add_track", name: "Room", kind: "return" })).outcomes[0].created[0] as number;
  await send({ type: "set_send", track, target: ret, level_db: -12, pre_fader: true });
  const level = (p: { tracks: { id: number; sends?: { level_db: number; pre_fader: boolean }[] }[] }) => p.tracks.find((t) => t.id === track)?.sends?.[0];

  await page.getByRole("tab", { name: /Routing/ }).click();
  const cell = page.locator("td.rt-send").first();
  await cell.click({ modifiers: ["Control"] });
  await page.keyboard.type("-7,5");
  await page.keyboard.press("Enter");
  await expectProject(request, (p) => level(p)?.level_db === -7.5 && level(p)?.pre_fader, "the typed level, still pre-fader");

  await cell.focus();
  await page.keyboard.press("Enter");
  await page.keyboard.type("-30");
  await page.keyboard.press("Escape");
  await expect(cell).toBeFocused();
  await expect(cell).toContainText("-7.5");
});
