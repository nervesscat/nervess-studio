// A performance budget for playback: the main thread's busy time per second while a demo song
// plays (meters, playheads, the position display all moving). The UI must leave a weak laptop
// most of its core: everything per frame should be canvas pixels or compositor animations, no
// React renders, layouts or page repaints.
//
// Budgets are in ms of main-thread work per second of playback (Chrome's TaskDuration), loose
// enough for a slow CI machine; PERF_BUDGET_SCALE scales them (e.g. 1.5 on a very slow box).

import { resolve } from "node:path";
import type { Page } from "@playwright/test";
import { expect, lanesAt, test } from "./fixtures";

const DEMO = resolve(import.meta.dirname, "../../demos/funk-night-shift-boogie/funk-night-shift-boogie.nervess");
const SCALE = Number(process.env.PERF_BUDGET_SCALE ?? 1);

/** Main-thread busy ms per second over `ms` of what the page is doing now. */
async function busyPerSecond(page: Page, ms: number) {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Performance.enable");
  const read = async () =>
    Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map((m) => [m.name, m.value]));
  const a = await read();
  await page.waitForTimeout(ms);
  const b = await read();
  const secs = b.Timestamp - a.Timestamp;
  const per = (k: string) => ((b[k] - a[k]) * 1000) / secs;
  await cdp.detach();
  return { task: per("TaskDuration"), script: per("ScriptDuration"), layout: per("LayoutDuration"), layouts: (b.LayoutCount - a.LayoutCount) / secs };
}

async function openDemo(page: Page) {
  const r = await page.request.post("/api/files/open", { data: { path: DEMO } });
  expect(r.ok()).toBe(true);
  await expect(page.getByTestId("track-header")).toHaveCount(6);
}

async function play(page: Page, on: boolean) {
  const r = await page.request.post("/api/transport", { data: { action: on ? "play" : "stop" } });
  expect(r.ok()).toBe(true);
}

test("playing a demo stays inside the main-thread budget", async ({ studio: page }, testInfo) => {
  await openDemo(page);
  await play(page, true);
  await expect(page.locator(".tp-lcd-main")).not.toHaveText("1:1:000");
  await page.waitForTimeout(1000);
  const m = await busyPerSecond(page, 4000);
  await play(page, false);
  testInfo.annotations.push({ type: "perf", description: `playlist: ${JSON.stringify(m)}` });
  console.log(`perf playlist playing: ${m.task.toFixed(1)} ms/s busy, ${m.script.toFixed(1)} ms/s script, ${m.layouts.toFixed(0)} layouts/s`);
  expect(m.task).toBeLessThan(200 * SCALE);
  // Nothing on screen moves by layout while playing: the playheads glide on the compositor and
  // the position display is a canvas.
  expect(m.layouts).toBeLessThan(10);
});

test("playing with the piano roll open stays inside the budget", async ({ studio: page }, testInfo) => {
  await openDemo(page);
  // The Keys track's first clip, open in the piano roll.
  const { lanes, position } = await lanesAt(page, 1, 3);
  await lanes.dblclick({ position });
  await expect(page.getByTestId("pianoroll-grid")).toBeVisible();
  await play(page, true);
  // While playing, the piano roll's playhead glides over the grid (the canvas is not repainted).
  await expect(page.getByTestId("pianoroll-playhead")).toBeVisible();
  await page.waitForTimeout(1000);
  const m = await busyPerSecond(page, 4000);
  await play(page, false);
  await expect(page.getByTestId("pianoroll-playhead")).toHaveCount(0);
  testInfo.annotations.push({ type: "perf", description: `piano roll: ${JSON.stringify(m)}` });
  console.log(`perf piano roll playing: ${m.task.toFixed(1)} ms/s busy, ${m.script.toFixed(1)} ms/s script, ${m.layouts.toFixed(0)} layouts/s`);
  expect(m.task).toBeLessThan(200 * SCALE);
  expect(m.layouts).toBeLessThan(10);
});

/** Animation frames requested per second over `ms`, counted by wrapping requestAnimationFrame. */
async function framesPerSecond(page: Page, ms: number) {
  await page.evaluate(() => {
    const w = window as unknown as { __frames?: number; __raf?: typeof requestAnimationFrame };
    if (!w.__raf) {
      w.__raf = window.requestAnimationFrame.bind(window);
      w.__frames = 0;
      window.requestAnimationFrame = (cb) => {
        w.__frames!++;
        return w.__raf!(cb);
      };
    }
    w.__frames = 0;
  });
  await page.waitForTimeout(ms);
  const n = await page.evaluate(() => (window as unknown as { __frames: number }).__frames);
  return n / (ms / 1000);
}

test("stopped: the frame loop goes quiet, in the arrange view and in the mixer, input and controllers tabs", async ({ studio: page }, testInfo) => {
  await openDemo(page);
  await page.waitForTimeout(1000);
  const rates: Record<string, number> = { arrange: await framesPerSecond(page, 4000) };
  for (const tab of ["Mixer", "Input", "Controllers"]) {
    await page.getByRole("tab", { name: new RegExp(tab) }).click();
    await page.waitForTimeout(1000);
    rates[tab] = await framesPerSecond(page, 4000);
  }
  const text = Object.entries(rates).map(([k, v]) => `${k} ${v.toFixed(1)}`).join(", ");
  testInfo.annotations.push({ type: "perf", description: `stopped rAF/s: ${text}` });
  console.log(`perf stopped rAF/s: ${text}`);
  for (const [k, v] of Object.entries(rates)) expect(v, `${k} view`).toBeLessThan(2);
});
