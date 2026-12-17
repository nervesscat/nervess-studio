// Workspaces (status bar, right end): each keeps the layout it was left in; asking for the one
// showing starts it over. In a narrow window the side panes are transient drawers, so workspace
// and layout commands still update and save the wide layout, and widening restores that layout.

import type { Page } from "@playwright/test";
import { expect, shot, test } from "./fixtures";

type StoredState = {
  ui: { browserOpen?: boolean; logOpen?: boolean; workspace?: string; theme?: string } | null;
  ws: { active: string; layouts: Record<string, Record<string, unknown>> } | null;
};

const readStored = (page: Page) =>
  page.evaluate(() => {
    const parse = (key: string) => {
      try {
        return JSON.parse(localStorage.getItem(key) ?? "null");
      } catch {
        return null;
      }
    };
    const all = parse("nervess.workspaces.v1") as {
      key: string;
      ws: { active: string; layouts: Record<string, Record<string, unknown>> };
    }[] | null;
    const ws = Array.isArray(all) ? (all.find((entry) => entry.key === "(unsaved)")?.ws ?? all[0]?.ws ?? null) : null;
    return {
      ui: parse("nervess.ui.v1") as { browserOpen?: boolean; logOpen?: boolean; workspace?: string; theme?: string } | null,
      ws,
    };
  }) as Promise<StoredState>;

test("workspaces keep their layouts, and the one showing starts over when asked again", async ({ studio: page }, testInfo) => {
  const ws = page.getByRole("radiogroup", { name: "Workspace" });
  const browser = page.locator("aside.side-pane-left");
  const activeTab = page.locator(".tab.active");

  // Mix: the mixer tall, the side panes away.
  await ws.getByRole("radio", { name: "Mix" }).click();
  await expect(activeTab).toHaveText(/Mixer/);
  await expect(browser).toHaveCount(0);
  // In Mix, bring the browser back (F8).
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("F8");
  await expect(browser).toHaveCount(1);
  await shot(page, testInfo, "mix-with-browser");

  // Arrange (where the studio started): back as it was left, the piano roll under the playlist.
  await ws.getByRole("radio", { name: "Arrange" }).click();
  await expect(ws.getByRole("radio", { name: "Arrange" })).toHaveAttribute("aria-checked", "true");
  await expect(activeTab).toHaveText(/Piano roll/);
  // Arrange again: its default, the editors away.
  await ws.getByRole("radio", { name: "Arrange" }).click();
  await expect(page.locator(".bottom-area.collapsed")).toHaveCount(1);

  // Back to Mix: as it was left, browser included.
  await ws.getByRole("radio", { name: "Mix" }).click();
  await expect(activeTab).toHaveText(/Mixer/);
  await expect(browser).toHaveCount(1);

  // Mix again: its default, without the browser.
  await ws.getByRole("radio", { name: "Mix" }).click();
  await expect(browser).toHaveCount(0);
});

test("narrow workspace switch updates the wide layout and survives widening", async ({ studio: page }, testInfo) => {
  const ws = page.getByRole("radiogroup", { name: "Workspace" });
  // Arrange wide with both panes open.
  await expect(page.locator("aside.side-pane")).toHaveCount(2);
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.locator("aside.side-pane")).toHaveCount(0);
  await expect(page.locator("button.side-rail")).toHaveCount(2);

  // Switch to Mix while narrow: Mix's closed wide layout is saved, not the drawers.
  await ws.getByRole("radio", { name: "Mix" }).click();
  await expect(ws.getByRole("radio", { name: "Mix" })).toHaveAttribute("aria-checked", "true");
  await expect(page.locator("aside.side-pane")).toHaveCount(0);
  await expect.poll(async () => (await readStored(page)).ui).toMatchObject({
    workspace: "mix",
    browserOpen: false,
    logOpen: false,
  });
  await expect.poll(async () => (await readStored(page)).ws?.active).toBe("mix");
  await expect.poll(async () => (await readStored(page)).ws?.layouts.mix).toMatchObject({
    browserOpen: false,
    logOpen: false,
  });
  await expect.poll(async () => (await readStored(page)).ws?.layouts.arrange).toMatchObject({
    browserOpen: true,
    logOpen: true,
  });

  // Widening shows Mix with the side panes closed, saved closed and Arrange still open.
  await page.setViewportSize({ width: 1600, height: 1000 });
  await expect(ws.getByRole("radio", { name: "Mix" })).toHaveAttribute("aria-checked", "true");
  await expect(page.locator("aside.side-pane")).toHaveCount(0);
  await expect(page.locator("button.side-rail")).toHaveCount(2);
  await expect(page.locator(".tab.active")).toHaveText(/Mixer/);
  const after = await readStored(page);
  expect(after.ui).toMatchObject({ workspace: "mix", browserOpen: false, logOpen: false });
  expect(after.ws?.layouts.mix).toMatchObject({ browserOpen: false, logOpen: false });
  expect(after.ws?.layouts.arrange).toMatchObject({ browserOpen: true, logOpen: true });
  await shot(page, testInfo, "workspaces-mix-closed-after-narrow-widen");
});

test("asking for Arrange in a narrow window from closed panes opens its drawer and is restored when widened", async ({ studio: page }, testInfo) => {
  const ws = page.getByRole("radiogroup", { name: "Workspace" });
  await expect(page.locator("aside.side-pane")).toHaveCount(2);
  await page.locator("body").click({ position: { x: 800, y: 300 } });
  await page.keyboard.press("F8");
  await page.keyboard.press("F10");
  await expect(page.locator("aside.side-pane")).toHaveCount(0);
  await expect.poll(async () => (await readStored(page)).ui).toMatchObject({ browserOpen: false, logOpen: false });
  await expect.poll(async () => (await readStored(page)).ws?.layouts.arrange).toMatchObject({
    browserOpen: false,
    logOpen: false,
  });

  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.locator("aside.side-pane")).toHaveCount(0);
  await expect(page.locator("button.side-rail")).toHaveCount(2);

  // Ctrl+Alt+1 asks for Arrange again (starts it over): narrow opens its browser drawer and
  // saves the wide layout open.
  await page.keyboard.press("Control+Alt+Digit1");
  await expect(page.locator('.side-pane[data-scope="browser"]')).toBeVisible();
  await expect(ws.getByRole("radio", { name: "Arrange" })).toHaveAttribute("aria-checked", "true");
  await expect.poll(async () => (await readStored(page)).ui).toMatchObject({
    workspace: "arrange",
    browserOpen: true,
    logOpen: true,
  });
  await expect.poll(async () => (await readStored(page)).ws?.layouts.arrange).toMatchObject({
    browserOpen: true,
    logOpen: true,
  });

  // Widening shows both of Arrange's panes and keeps them saved.
  await page.setViewportSize({ width: 1600, height: 1000 });
  await expect(page.locator("aside.side-pane")).toHaveCount(2);
  const after = await readStored(page);
  expect(after.ui).toMatchObject({ workspace: "arrange", browserOpen: true, logOpen: true });
  expect(after.ws?.layouts.arrange).toMatchObject({ browserOpen: true, logOpen: true });
  await shot(page, testInfo, "workspaces-arrange-reopened-from-closed-narrow");
});

test("fresh narrow load keeps saved wide and workspace layouts through drawer toggles", async ({ studio: page, context }, testInfo) => {
  const wideLayout = {
    bottomTab: "pianoroll",
    bottomOpen: false,
    browserOpen: true,
    logOpen: true,
    browserWidth: 230,
    logWidth: 260,
    bottomHeight: 300,
  };
  const wideUi = { ...wideLayout, workspace: "arrange", theme: "graphite" };
  await page.evaluate(
    ({ layout, ui }) => {
      localStorage.setItem("nervess.ui.v1", JSON.stringify(ui));
      localStorage.setItem(
        "nervess.workspaces.v1",
        JSON.stringify([{ key: "(unsaved)", ws: { active: "arrange", layouts: { arrange: layout } } }]),
      );
    },
    { layout: wideLayout, ui: wideUi },
  );

  const narrowPage = await context.newPage();
  await narrowPage.addInitScript(() => localStorage.setItem("nervess.welcome.seen", "1"));
  await narrowPage.setViewportSize({ width: 390, height: 844 });
  await narrowPage.goto("/");
  await expect(narrowPage.getByRole("button", { name: "+ Track" })).toBeVisible();
  await expect(narrowPage.locator("aside.side-pane")).toHaveCount(0);
  await expect(narrowPage.locator("button.side-rail")).toHaveCount(2);

  // Past the workspace save debounce: the fresh narrow load left the saved layouts alone.
  await narrowPage.waitForTimeout(700);
  let stored = await readStored(narrowPage);
  expect(stored.ui).toMatchObject({ workspace: "arrange", browserOpen: true, logOpen: true });
  expect(stored.ws?.layouts.arrange).toMatchObject({ browserOpen: true, logOpen: true });

  // Narrow drawer toggles and a theme change leave the saved wide and workspace layouts alone.
  await narrowPage.keyboard.press("F8");
  await expect(narrowPage.locator('.side-pane[data-scope="browser"]')).toBeVisible();
  await narrowPage.keyboard.press("F10");
  await expect(narrowPage.locator('.side-pane[data-scope="log"]')).toBeVisible();
  await narrowPage.keyboard.press("Escape");
  await expect(narrowPage.locator("aside.side-pane")).toHaveCount(0);
  await narrowPage.locator(".panel.pl").focus();
  await narrowPage.keyboard.press("Control+Alt+T");
  await expect.poll(() => narrowPage.evaluate(() => document.documentElement.dataset.theme ?? "graphite")).not.toBe("graphite");
  await narrowPage.waitForTimeout(700);
  stored = await readStored(narrowPage);
  expect(stored.ui).toMatchObject({ workspace: "arrange", browserOpen: true, logOpen: true });
  expect(stored.ws?.layouts.arrange).toMatchObject({ browserOpen: true, logOpen: true });

  // Widening restores both saved wide panes.
  await narrowPage.setViewportSize({ width: 1600, height: 1000 });
  await expect(narrowPage.locator("aside.side-pane")).toHaveCount(2);
  stored = await readStored(narrowPage);
  expect(stored.ui).toMatchObject({ workspace: "arrange", browserOpen: true, logOpen: true });
  expect(stored.ws?.layouts.arrange).toMatchObject({ browserOpen: true, logOpen: true });
  await shot(narrowPage, testInfo, "workspaces-fresh-narrow-keeps-wide-layout");
  await narrowPage.close();
});

test("widening restores the wide layout another tab saved while this one was narrow", async ({ studio: tabB, context }, testInfo) => {
  // Tab B is wide with both panes open; Tab A opens narrow in the same context.
  await expect(tabB.locator("aside.side-pane")).toHaveCount(2);
  const tabA = await context.newPage();
  await tabA.addInitScript(() => localStorage.setItem("nervess.welcome.seen", "1"));
  await tabA.setViewportSize({ width: 390, height: 844 });
  await tabA.goto("/");
  await expect(tabA.getByRole("button", { name: "+ Track" })).toBeVisible();
  await expect(tabA.locator("aside.side-pane")).toHaveCount(0);
  await expect(tabA.locator("button.side-rail")).toHaveCount(2);

  // Tab B closes the Browser pane wide: storage says Browser closed, log open.
  await tabB.bringToFront();
  await tabB.locator("body").click({ position: { x: 800, y: 300 } });
  await tabB.keyboard.press("F8");
  await expect(tabB.locator("aside.side-pane")).toHaveCount(1);
  await expect(tabB.locator('.side-pane[data-scope="log"]')).toHaveCount(1);
  await expect.poll(async () => (await readStored(tabB)).ui).toMatchObject({ browserOpen: false, logOpen: true });
  await expect.poll(async () => (await readStored(tabB)).ws?.layouts.arrange).toMatchObject({
    browserOpen: false,
    logOpen: true,
  });

  // Tab A opens and closes its narrow drawers; that changes nothing saved.
  await tabA.bringToFront();
  await tabA.keyboard.press("F10");
  await expect(tabA.locator('.side-pane[data-scope="log"]')).toBeVisible();
  await tabA.keyboard.press("Escape");
  await expect(tabA.locator("aside.side-pane")).toHaveCount(0);
  const beforeWiden = await readStored(tabA);
  expect(beforeWiden.ui).toMatchObject({ browserOpen: false, logOpen: true });

  // Widening Tab A restores Tab B's wide layout instead of its stale pre-narrow snapshot.
  await tabA.setViewportSize({ width: 1600, height: 1000 });
  await expect(tabA.locator("aside.side-pane")).toHaveCount(1);
  await expect(tabA.locator('.side-pane[data-scope="log"]')).toHaveCount(1);
  await expect(tabA.locator('.side-pane[data-scope="browser"]')).toHaveCount(0);
  const after = await readStored(tabA);
  expect(after.ui).toMatchObject({ browserOpen: false, logOpen: true });
  expect(after.ws?.layouts.arrange).toMatchObject({ browserOpen: false, logOpen: true });

  // Tab B's saved layout is untouched and its own view still shows the log pane only.
  const other = await readStored(tabB);
  expect(other.ui).toMatchObject({ browserOpen: false, logOpen: true });
  await expect(tabB.locator("aside.side-pane")).toHaveCount(1);
  await expect(tabB.locator('.side-pane[data-scope="browser"]')).toHaveCount(0);
  await shot(tabA, testInfo, "workspaces-multi-tab-narrow-widen-keeps-wide-layout");
  await tabA.close();
});


test("narrow theme save after another tab switched workspace widens to this workspace's saved panes", async ({ studio: tabB, context }, testInfo) => {
  // Tab A opens narrow while Arrange still has both panes open.
  await expect(tabB.locator("aside.side-pane")).toHaveCount(2);
  const tabA = await context.newPage();
  await tabA.addInitScript(() => localStorage.setItem("nervess.welcome.seen", "1"));
  await tabA.setViewportSize({ width: 390, height: 844 });
  await tabA.goto("/");
  await expect(tabA.getByRole("button", { name: "+ Track" })).toBeVisible();

  // Tab B closes the Browser pane in Arrange, then switches to Mix.
  await tabB.bringToFront();
  await tabB.locator("body").click({ position: { x: 800, y: 300 } });
  await tabB.keyboard.press("F8");
  await expect(tabB.locator('.side-pane[data-scope="log"]')).toHaveCount(1);
  await expect(tabB.locator('.side-pane[data-scope="browser"]')).toHaveCount(0);
  await expect.poll(async () => (await readStored(tabB)).ws?.layouts.arrange).toMatchObject({
    browserOpen: false,
    logOpen: true,
  });
  const wsB = tabB.getByRole("radiogroup", { name: "Workspace" });
  await wsB.getByRole("radio", { name: "Mix" }).click();
  await expect.poll(async () => (await readStored(tabB)).ui).toMatchObject({
    workspace: "mix",
    browserOpen: false,
    logOpen: false,
  });
  await expect.poll(async () => (await readStored(tabB)).ws?.active).toBe("mix");
  expect((await readStored(tabB)).ws?.layouts.arrange).toMatchObject({ browserOpen: false, logOpen: true });

  // Tab A changes the theme narrow: its stale wide flags are not written; Arrange's stored
  // layout (Browser closed, log open) is kept in the UI save.
  await tabA.bringToFront();
  await tabA.locator(".panel.pl").focus();
  await tabA.keyboard.press("Control+Alt+T");
  await expect.poll(() => tabA.evaluate(() => document.documentElement.dataset.theme ?? "graphite")).not.toBe("graphite");
  await expect.poll(async () => (await readStored(tabA)).ui).toMatchObject({
    workspace: "arrange",
    browserOpen: false,
    logOpen: true,
  });
  expect((await readStored(tabA)).ws?.layouts.arrange).toMatchObject({ browserOpen: false, logOpen: true });

  // Widening shows Arrange with the log pane only.
  await tabA.setViewportSize({ width: 1600, height: 1000 });
  await expect(tabA.locator("aside.side-pane")).toHaveCount(1);
  await expect(tabA.locator('.side-pane[data-scope="log"]')).toHaveCount(1);
  await expect(tabA.locator('.side-pane[data-scope="browser"]')).toHaveCount(0);
  expect((await readStored(tabA)).ui).toMatchObject({ workspace: "arrange", browserOpen: false, logOpen: true });
  await shot(tabA, testInfo, "workspaces-multi-tab-theme-save-widens-to-stored-layout");
  await tabA.close();
});
