// Shared helpers: a fresh project per test, the studio's own view of the project, screenshots
// as attachments, and the canvas coordinates of the playlist and the piano roll.

import { test as base, expect, type APIRequestContext, type Locator, type Page, type TestInfo } from "@playwright/test";
import type { Project, Track } from "../src/api/types";

/** The project as the studio has it (not as the DOM shows it). */
export async function project(request: APIRequestContext): Promise<Project> {
  const r = await request.get("/api/project");
  expect(r.ok()).toBe(true);
  return (await r.json()) as Project;
}

/** Waits until the studio's project passes `check` (it throws or returns false until then). */
export async function expectProject(request: APIRequestContext, check: (p: Project) => unknown, message?: string) {
  await expect
    .poll(
      async () => {
        const p = await project(request);
        try {
          return (await check(p)) !== false;
        } catch {
          return false;
        }
      },
      { message, timeout: 5_000 },
    )
    .toBe(true);
  return project(request);
}

/** A full-page screenshot attached to the test's report. */
export async function shot(page: Page, testInfo: TestInfo, name: string) {
  await testInfo.attach(name, { body: await page.screenshot({ fullPage: true }), contentType: "image/png" });
}

const num = async (l: Locator, attr: string) => Number(await l.getAttribute(attr));

/** Clicks the playlist lanes at a beat in a track row (double-click by default: a new clip). */
export async function lanesAt(page: Page, beat: number, row: number) {
  const lanes = page.getByTestId("playlist-lanes");
  const pxPerBeat = await num(lanes, "data-px-per-beat");
  const scrollX = await num(lanes, "data-scroll-x");
  const scrollY = await num(lanes, "data-scroll-y");
  const trackH = await num(lanes, "data-track-h");
  return { lanes, position: { x: beat * pxPerBeat - scrollX + 4, y: row * trackH - scrollY + trackH / 2 } };
}

// Piano roll layout constants (src/panels/PianoRoll/geometry.ts).
const KEYS_W = 52;
const RULER_H = 20;
const VEL_H = 64;

/** The point in the piano roll's grid for a pitch at a beat (relative to the clip start). */
export async function gridAt(page: Page, pitch: number, beat: number) {
  const grid = page.getByTestId("pianoroll-grid");
  await expect.poll(async () => (await grid.boundingBox())?.width ?? 0).toBeGreaterThan(KEYS_W);
  const beatPx = await num(grid, "data-beat-px");
  const keyH = await num(grid, "data-key-h");
  const scrollBeat = await num(grid, "data-scroll-beat");
  const topPitch = await num(grid, "data-top-pitch");
  const height = (await grid.boundingBox())!.height;
  const y = RULER_H + (topPitch - pitch) * keyH + keyH / 2;
  expect(y, `pitch ${pitch} is on screen`).toBeGreaterThan(RULER_H);
  expect(y, `pitch ${pitch} is on screen`).toBeLessThan(height - VEL_H);
  return {
    grid,
    position: { x: KEYS_W + (beat - scrollBeat) * beatPx + 3, y },
  };
}

/** The UI's "+ Track" button; resolves with the track the studio made. */
export async function addTrackFromUi(page: Page, request: APIRequestContext): Promise<Track> {
  const before = (await project(request)).tracks.length;
  await page.getByRole("button", { name: "+ Track" }).click();
  const p = await expectProject(request, (p) => p.tracks.length === before + 1, "a track is added");
  return p.tracks[p.tracks.length - 1];
}

/** Every test starts from a new, empty project with a freshly loaded UI. */
export const test = base.extend<{ studio: Page }>({
  studio: async ({ page, request }, use) => {
    const r = await request.post("/api/files/new", { data: {} });
    expect(r.ok()).toBe(true);
    // A taller editor area than the default, so the piano roll shows two octaves.
    await page.addInitScript(() => {
      localStorage.setItem("nervess.ui.v1", JSON.stringify({ bottomHeight: 480 }));
      // The first-run welcome would cover the window and eat each test's first click.
      localStorage.setItem("nervess.welcome.seen", "1");
    });
    await page.goto("/");
    // The playlist shows its toolbar once the project arrived over the socket.
    await expect(page.getByRole("button", { name: "+ Track" })).toBeVisible();
    await expect(page.getByText("Loading devices…")).toHaveCount(0);
    await use(page);
  },
});

/**
 * Answers the next question the studio asks (overlays/Ask): a text to type, true for yes, false
 * to cancel. Call it before what raises the question; it resolves to the question's words.
 */
export async function answerNext(page: Page, answer: string | boolean): Promise<string> {
  const ask = page.getByTestId("ask");
  await ask.waitFor();
  const words = await ask.locator(".ask-body").innerText();
  if (typeof answer === "string") await ask.getByRole("textbox").fill(answer);
  await (answer === false ? ask.getByRole("button", { name: "Cancel" }) : ask.locator("button[type=submit]")).click();
  return words;
}

export { expect };
