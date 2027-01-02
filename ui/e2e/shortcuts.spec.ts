// Global shortcuts not covered elsewhere: F8 / F10 hide and show the browser and the action
// log, Ctrl+F opens the browser and focuses its search (even from a text field), End goes to
// the song's end, Ctrl+R starts and stops recording on the armed track, and Ctrl+Alt+N starts a new project
// (asking first when there are unsaved changes).

import type { APIRequestContext } from "@playwright/test";
import { addTrackFromUi, answerNext, expect, expectProject, lanesAt, test } from "./fixtures";

const position = async (request: APIRequestContext) => ((await (await request.get("/api/transport")).json()) as { position_beats: number }).position_beats;

test("global keys: F8, F10, Ctrl+F, End, Ctrl+R twice, Ctrl+Alt+N", async ({ studio: page, request }) => {
  const neutral = () => page.locator("body").click({ position: { x: 800, y: 300 } });
  const search = page.getByPlaceholder("Search devices and presets");
  const log = page.getByRole("tab", { name: "Action log" });

  // F8: the browser goes away and comes back.
  await neutral();
  await expect(search).toBeVisible();
  await page.keyboard.press("F8");
  await expect(search).toHaveCount(0);
  await page.keyboard.press("F8");
  await expect(search).toBeVisible();

  // F10: the action log likewise.
  await expect(log).toBeVisible();
  await page.keyboard.press("F10");
  await expect(log).toHaveCount(0);
  await page.keyboard.press("F10");
  await expect(log).toBeVisible();

  // Ctrl+F with the browser hidden: it opens with its search focused, from a text field too.
  await page.keyboard.press("F8");
  await expect(search).toHaveCount(0);
  await page.keyboard.press("Control+f");
  await expect(search).toBeFocused();
  await search.fill("delay");
  await page.keyboard.press("Control+f");
  await expect(search).toBeFocused();

  // End: the playhead goes to where the last clip ends.
  await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "T", kind: "instrument" }] } });
  const p = await expectProject(request, (p) => p.tracks.length === 1);
  await request.post("/api/commands", { data: { commands: [{ type: "add_midi_clip", track: p.tracks[0].id, start: 8, length: 6 }] } });
  await expectProject(request, (p) => p.clips.length === 1);
  await expect(page.locator(".tp-lcd-main")).toHaveText("1:1:000");
  await neutral();
  await page.keyboard.press("End");
  await expect.poll(() => position(request)).toBe(14);
  await page.keyboard.press("Home");
  await expect.poll(() => position(request)).toBe(0);

  // Ctrl+R on an armed track: recording starts (or counts in), and stops again.
  await request.post("/api/commands", { data: { commands: [{ type: "set_track_armed", track: p.tracks[0].id, armed: true }] } });
  const rec = page.locator(".tp").getByTestId("record");
  await expect(rec).toHaveAttribute("title", /^Record on 1 armed track/);
  await page.keyboard.press("Control+r");
  await expect(rec).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Control+r");
  await expect(rec).toHaveAttribute("aria-pressed", "false");

  // Ctrl+Alt+N with unsaved changes asks first: dismissing keeps the project, accepting
  // starts a new, empty one.
  const declined = answerNext(page, false);
  await page.keyboard.press("Control+Alt+n");
  await declined;
  await expectProject(request, (p) => p.tracks.length === 1, "kept after dismissing");
  await page.keyboard.press("Control+Alt+n");
  const ask = page.getByTestId("ask");
  await expect(ask).toContainText("Save the changes");
  await ask.getByRole("button", { name: "Don't save" }).click();
  await expectProject(request, (p) => p.tracks.length === 0 && p.clips.length === 0, "a new project");
  await expect(page.locator('[data-testid="track-header"]')).toHaveCount(0);
});

test("a panel keeps its keys after the palette, a menu and a dialog close", async ({ studio: page, request }) => {
  for (let i = 0; i < 2; i++) await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip");
  await page.locator(".panel.pl").focus();
  const closed = [
    () => page.keyboard.press("Control+k"),
    () => page.keyboard.press("Control+,"),
    async () => {
      await page.getByRole("menuitem", { name: "Edit", exact: true }).click();
    },
  ];
  for (const [i, open] of closed.entries()) {
    await open();
    await page.waitForTimeout(150);
    await page.keyboard.press("Escape");
    await page.keyboard.press("Control+a");
    await page.keyboard.press("Control+d");
    await expectProject(request, (p) => p.clips.length === 2 ** (i + 1), "the playlist's keys work");
  }
});

test("a dropdown gives the keys back once something was picked with the mouse", async ({ studio: page, request }) => {
  const playing = async () => ((await (await request.get("/api/transport")).json()) as { playing: boolean }).playing;
  const mode = page.locator("select").filter({ has: page.locator("option", { hasText: "Takes" }) }).first();
  await mode.click();
  await mode.selectOption({ label: "Takes" });
  await expect(mode).not.toBeFocused();
  await page.keyboard.press("Space");
  await expect.poll(playing).toBe(true);
  await page.keyboard.press("Space");
  await expect.poll(playing).toBe(false);
  // Reached with the keyboard it keeps the focus, for the next arrow.
  await mode.focus();
  await page.keyboard.press("ArrowUp");
  await expect(mode).toBeFocused();
});

test("the studio's own keys work in every field, also one that keeps its keys", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  await page.evaluate(() => ((window as unknown as { same: boolean }).same = true));
  const same = () => page.evaluate(() => (window as unknown as { same?: boolean }).same === true);
  const rename = async () => {
    await page.locator(".pl-track-name").first().dblclick();
    await page.keyboard.type("Beat");
  };
  // F9 shows the mixer, and what was typed is kept.
  await rename();
  await page.keyboard.press("F9");
  await expect(page.locator(".tab.active")).toHaveText(/Mixer/);
  await expectProject(request, (p) => p.tracks[0].name === "Beat", "the name typed");
  // F5 goes to the playlist; it does not reload the page, from a typed tempo either.
  await page.locator(".tp .w-number").first().dblclick();
  await page.keyboard.press("F5");
  await expect(page.locator(".panel.pl")).toBeFocused();
  // Ctrl+S asks where to save, in the studio's words.
  await rename();
  await page.keyboard.press("Control+s");
  await expect(page.getByRole("dialog")).toContainText("Save project as");
  // A question keeps its keys: F5 in it does nothing.
  await page.keyboard.press("Escape");
  await page.getByRole("menuitem", { name: "File", exact: true }).click();
  await page.locator(".cm-item", { hasText: "Save a copy" }).click();
  await page.keyboard.press("F5");
  await expect(page.getByRole("dialog").getByRole("textbox")).toBeFocused();
  expect(await same()).toBe(true);
});

test("Ctrl+A where there is nothing to select leaves the page's words alone", async ({ studio: page }) => {
  await page.getByRole("tab", { name: /Mixer/ }).click();
  await page.keyboard.press("Control+a");
  expect(await page.evaluate(() => getSelection()?.toString() ?? "")).toBe("");
  // In a field it selects what is typed there.
  const search = page.getByPlaceholder("Search devices and presets");
  await search.fill("bass");
  await page.keyboard.press("Control+a");
  await page.keyboard.type("pad");
  await expect(search).toHaveValue("pad");
});
