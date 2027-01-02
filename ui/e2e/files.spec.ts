import { addTrackFromUi, expect, expectProject, project, shot, test } from "./fixtures";

test("saves a project, starts a new one and opens it again", async ({ studio: page, request }, testInfo) => {
  const name = `e2e song ${Date.now()}`;
  const track = await addTrackFromUi(page, request);
  await page.locator(".br-row.br-device", { hasText: "Chip 2A03" }).dblclick();
  await expectProject(request, (p) => p.tracks[0].instrument?.kind === "synth.chip");
  await page.locator(`[data-testid="track-header"][data-track-id="${track.id}"]`).getByRole("button", { name: "M", exact: true }).click();
  let p = await expectProject(request, (p) => p.tracks[0].mute && p.file?.dirty === true, "dirty and muted");
  await expect(page).toHaveTitle(/^● /);

  // Ctrl+S on a project without a file asks where to save it.
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+s");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("Save project as");
  await dialog.getByRole("textbox").fill(name);
  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  p = await expectProject(request, (p) => p.file?.dirty === false && !!p.file.path, "saved");
  const path = p.file!.path!;
  expect(path).toMatch(new RegExp(`${name}\\.nervess$`));
  const current = await (await request.get("/api/files/current")).json();
  expect(current).toMatchObject({ path, dirty: false });
  await expect(page).not.toHaveTitle(/^● /);
  await shot(page, testInfo, "saved");

  // An edit, then File → Save writes it to the same file.
  await page.getByRole("button", { name: "+ Track" }).click();
  await expectProject(request, (p) => p.tracks.length === 2 && p.file?.dirty === true);
  await page.getByRole("menubar").getByRole("menuitem", { name: "File" }).click();
  await page.locator(".cm-label", { hasText: /^Save project/ }).click();
  await expectProject(request, (p) => p.file?.dirty === false && p.file.path === path, "saved again");

  // File → New project: empty, no file.
  await page.getByRole("menubar").getByRole("menuitem", { name: "File" }).click();
  await page.locator(".cm-label", { hasText: /^New project$/ }).click();
  p = await expectProject(request, (p) => p.tracks.length === 0 && p.file?.path === null, "new project");
  await expect(page.locator('[data-testid="track-header"]')).toHaveCount(0);

  // File → Open…: the recent list has it.
  await page.getByRole("menubar").getByRole("menuitem", { name: "File" }).click();
  await page.locator(".cm-label", { hasText: /^Open project…$/ }).click();
  await expect(dialog).toContainText("Open project");
  await dialog.locator(".fd-item", { hasText: name }).first().click();
  await expect(dialog.getByRole("textbox")).toHaveValue(path);
  await dialog.getByRole("button", { name: "Open", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  p = await expectProject(request, (p) => p.tracks.length === 2, "opened");
  expect(p.file).toMatchObject({ path, dirty: false });
  expect(p.tracks[0]).toMatchObject({ mute: true, instrument: { kind: "synth.chip" } });
  expect(p.can_undo).toBe(false);
  await expect(page.locator('[data-testid="track-header"]')).toHaveCount(2);
  await expect(page.locator(`[data-testid="track-header"]`).first()).toContainText(/chip/i);
  expect((await project(request)).name).toBeTruthy();
  await shot(page, testInfo, "reopened");
});

test("lists the studio cannot read say so, and not that there is nothing", async ({ studio: page }) => {
  await page.route(/\/api\/(files\/(recent|versions)|history)/, (r) => r.fulfill({ status: 500, contentType: "application/json", body: '{"error":"permission denied"}' }));
  const open = async (menu: string, item: RegExp) => {
    await page.getByRole("menuitem", { name: menu, exact: true }).click();
    await page.locator(".cm-item", { hasText: item }).first().click();
    return page.getByRole("dialog").last();
  };
  const files = await open("File", /^Open project/);
  await expect(files.getByText("Could not read the recent projects.")).toBeVisible();
  await expect(files.getByText("No recent projects yet")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect((await open("File", /^Previous versions/)).getByText("Permission denied", { exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  const undo = await open("Edit", /^Undo history/);
  await expect(undo.getByText("Could not read the undo history.")).toBeVisible();
  await expect(undo.getByText("Original project")).toHaveCount(0);
});

test("while the studio is slow to answer, a dialog says it is loading, not that there is nothing", async ({ studio: page }) => {
  let answer = () => {};
  const held = new Promise<void>((r) => (answer = r));
  await page.route(/\/api\/files\/(versions|unsaved)$/, async (r) => {
    await held;
    await r.continue();
  });
  const open = async (item: RegExp) => {
    await page.getByRole("menuitem", { name: "File", exact: true }).click();
    await page.locator(".cm-item", { hasText: item }).first().click();
    return page.getByRole("dialog").last();
  };
  const unsaved = await open(/^Unsaved work/);
  await expect(unsaved.getByText("Loading…")).toBeVisible();
  await expect(unsaved.getByText("No unsaved work")).toHaveCount(0);
  answer();
  await expect(unsaved.getByText("Loading…")).toHaveCount(0);
});

test("typing a new name takes the place of the old one: a track's, Save as, Save as template", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  await page.locator(".pl-track-name").first().dblclick();
  await page.keyboard.type("Beat");
  await page.keyboard.press("Enter");
  await expectProject(request, (p) => p.tracks[0].name === "Beat", "the track is renamed");
  for (const item of [/^Save as…/, /^Save as template/]) {
    await page.getByRole("menuitem", { name: "File", exact: true }).click();
    await page.locator(".cm-item", { hasText: item }).first().click();
    const field = page.getByRole("dialog").getByRole("textbox").first();
    await expect(field).not.toHaveValue("");
    await page.keyboard.type("Take two");
    await expect(field).toHaveValue("Take two");
    await page.keyboard.press("Escape");
  }
});
