// The transport bar and its shortcuts: play / stop by button and Space, Home, typed position,
// tempo by Ctrl+arrows and by typing, loop and metronome toggles, and the view-switching keys.

import type { APIRequestContext } from "@playwright/test";
import { expect, expectProject, project, test } from "./fixtures";

interface Transport {
  playing: boolean;
  position_beats: number;
}
const transport = async (request: APIRequestContext): Promise<Transport> => (await request.get("/api/transport")).json();
const expectTransport = (request: APIRequestContext, check: (t: Transport) => boolean, message: string) =>
  expect.poll(async () => check(await transport(request)), { message }).toBe(true);

test("transport: play, stop, Space, Home and a typed position", async ({ studio: page, request }) => {
  const tp = page.locator(".tp");
  await tp.getByTitle("Play / stop (Space)").click();
  await expectTransport(request, (t) => t.playing, "plays");
  await expectTransport(request, (t) => t.position_beats > 0, "the playhead moves");
  await tp.getByTitle("Stop; again: back to start").click();
  await expectTransport(request, (t) => !t.playing, "stops");

  // Space toggles from anywhere outside a text field.
  await page.locator("body").click({ position: { x: 800, y: 300 } });
  await page.keyboard.press("Space");
  await expectTransport(request, (t) => t.playing, "Space plays");
  await page.keyboard.press("Space");
  await expectTransport(request, (t) => !t.playing, "Space stops");
  await page.keyboard.press("Home");
  await expectTransport(request, (t) => t.position_beats === 0, "Home goes to the start");

  // Typing a position seeks there (bar 3 of 4/4 = beat 8).
  await tp.getByTitle(/^Position/).click();
  const input = tp.locator(".tp-lcd input");
  await input.fill("3:1:000");
  await input.press("Enter");
  await expectTransport(request, (t) => Math.abs(t.position_beats - 8) < 1e-6, "seeks to bar 3");
  await expect(tp.locator(".tp-lcd-main")).toHaveText("3:1:000");

  // Ctrl+→ / Ctrl+← step a bar.
  await page.locator("body").click({ position: { x: 800, y: 300 } });
  await page.keyboard.press("Control+ArrowRight");
  await expectTransport(request, (t) => Math.abs(t.position_beats - 12) < 1e-6, "a bar later");
  await page.keyboard.press("Control+ArrowLeft");
  await page.keyboard.press("Control+ArrowLeft");
  await expectTransport(request, (t) => Math.abs(t.position_beats - 4) < 1e-6, "two bars earlier");
});

test("transport: tempo, loop and metronome; undo takes tempo back", async ({ studio: page, request }) => {
  const tp = page.locator(".tp");
  const start = (await project(request)).tempo_bpm;
  await page.locator("body").click({ position: { x: 800, y: 300 } });
  await page.keyboard.press("Control+ArrowUp");
  await page.keyboard.press("Control+ArrowUp");
  await expectProject(request, (p) => Math.abs(p.tempo_bpm - (start + 2)) < 1e-6, "tempo +2");
  await page.keyboard.press("Control+Shift+ArrowDown");
  await expectProject(request, (p) => Math.abs(p.tempo_bpm - (start + 1.9)) < 1e-6, "tempo −0.1");

  // Double-click the tempo field to type one.
  const field = tp.getByTitle(/^Tempo:/);
  await field.locator(".w-number").dblclick();
  const typed = field.locator("input.w-number");
  await typed.fill("97");
  await typed.press("Enter");
  await expectProject(request, (p) => Math.abs(p.tempo_bpm - 97) < 1e-6, "typed tempo");

  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => Math.abs(p.tempo_bpm - (start + 1.9)) < 1e-6, "undo restores the tempo");

  // Loop: the button and Ctrl+L switch a loop region on and off.
  await tp.getByTitle(/^Loop/).click();
  let p = await expectProject(request, (p) => p.loop_region !== null, "loop on");
  const region = p.loop_region!;
  expect(region[1]).toBeGreaterThan(region[0]);
  await page.locator("body").click({ position: { x: 800, y: 300 } });
  await page.keyboard.press("Control+l");
  await expectProject(request, (p) => p.loop_region === null, "loop off");
  await expect(tp.getByTitle(/^Loop/)).not.toHaveClass(/\bon\b/);
  await page.keyboard.press("Control+l");
  p = await expectProject(request, (p) => p.loop_region !== null, "loop back on");
  expect(p.loop_region).toEqual(region);

  // Metronome: a UI toggle, shown on the button.
  const metro = tp.getByTitle(/^Metronome \(/);
  const wasOn = await metro.evaluate((b) => b.classList.contains("on"));
  await page.keyboard.press("Control+m");
  await expect(metro).toHaveClass(wasOn ? /^(?!.*\bon\b)/ : /\bon\b/);
});

test("view keys: F6, F7, F9 switch the editor tabs; F1 opens the keyboard map", async ({ studio: page }) => {
  await page.locator("body").click({ position: { x: 800, y: 300 } });
  for (const [key, tab] of [
    ["F9", /Mixer/],
    ["F6", /Device rack/],
    ["F7", /Piano roll/],
  ] as const) {
    await page.keyboard.press(key);
    await expect(page.getByRole("tab", { name: tab })).toHaveAttribute("aria-selected", "true");
  }
  await page.keyboard.press("F1");
  await expect(page.getByText("Play / stop").first()).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
});
