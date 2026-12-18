// SoundFont presets: dropping an SF2 on a Multisampler copies it into the studio's library,
// registers its presets automatically, keeps playing after the original is deleted, and lets a
// new project pick one from the Presets panel in one undo step (Ctrl+Z restores the device).

import { expect, shot, test } from "./fixtures";
import type { APIRequestContext } from "@playwright/test";
import { existsSync, mkdtempSync, readFileSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// A tiny SoundFont with four presets (one repeated name, two audibly different sounds).
function multiPresetSf2(amplitude = 16_000): Buffer {
  const chunk = (id: string, body: Buffer) => {
    const head = Buffer.alloc(8);
    head.write(id, 0, "ascii");
    head.writeUInt32LE(body.length, 4);
    return Buffer.concat([head, body, body.length % 2 ? Buffer.from([0]) : Buffer.alloc(0)]);
  };
  const list = (id: string, parts: Buffer[]) => chunk("LIST", Buffer.concat([Buffer.from(id, "ascii"), ...parts]));
  const name = (s: string) => {
    const b = Buffer.alloc(20);
    b.write(s.slice(0, 20), 0, "ascii");
    return b;
  };
  const gen = (op: number, amount: number) => {
    const b = Buffer.alloc(4);
    b.writeUInt16LE(op, 0);
    b.writeInt16LE(amount, 2);
    return b;
  };
  const range = (op: number, lo: number, hi: number) => {
    const b = Buffer.alloc(4);
    b.writeUInt16LE(op, 0);
    b.writeUInt8(lo, 2);
    b.writeUInt8(hi, 3);
    return b;
  };
  const u16 = (v: number) => {
    const b = Buffer.alloc(2);
    b.writeUInt16LE(v, 0);
    return b;
  };
  const u32 = (v: number) => {
    const b = Buffer.alloc(4);
    b.writeUInt32LE(v, 0);
    return b;
  };

  const frames = 1000;
  const smpl = Buffer.alloc((frames + 46) * 2);
  for (let i = 0; i < frames + 46; i++) {
    const x = i < frames ? Math.sin((i / frames) * 10 * Math.PI * 2) : 0;
    smpl.writeInt16LE(Math.trunc(x * amplitude), i * 2);
  }

  // (name, bank, program, coarse tune, attenuation centibels)
  const presets: [string, number, number, number, number][] = [
    ["Piano", 0, 0, 0, 0],
    ["Ocarina", 0, 1, 12, 0],
    ["Flute", 0, 2, 0, 120],
    ["Piano", 1, 0, 0, 60],
  ];
  const phdr: Buffer[] = [];
  const pbag: Buffer[] = [];
  const pgen: Buffer[] = [];
  let gens = 0;
  let pbagIndex = 0;
  for (const [preset, bank, program, tune, att] of presets) {
    // phdr.bagNdx is the pbag record index; pbag.genNdx is the pgen record index.
    const bag = gens;
    phdr.push(name(preset), u16(program), u16(bank), u16(pbagIndex), Buffer.alloc(12));
    pbag.push(u16(bag), Buffer.alloc(2));
    pgen.push(gen(41, 0)); // INSTRUMENT 0
    gens += 1;
    if (tune) {
      pgen.push(gen(51, tune)); // COARSE_TUNE
      gens += 1;
    }
    if (att) {
      pgen.push(gen(48, att)); // ATTENUATION
      gens += 1;
    }
    pbagIndex += 1;
  }
  pbag.push(u16(gens), Buffer.alloc(2));
  pgen.push(gen(0, 0));
  phdr.push(name("EOP"), u16(0), u16(0), u16(pbagIndex), Buffer.alloc(12));

  const inst = Buffer.concat([name("Inst"), u16(0), name("EOI"), u16(1)]);
  const ibag = Buffer.concat([u16(0), Buffer.alloc(2), u16(3), Buffer.alloc(2)]);
  const igen = Buffer.concat([gen(54, 1), range(43, 0, 127), gen(53, 0), gen(0, 0)]);
  const shdr = Buffer.concat([
    name("sine"), u32(0), u32(frames), u32(100), u32(900), u32(44_100), Buffer.from([69, 0]), u16(0), u16(1),
    name("EOS"), Buffer.alloc(26),
  ]);
  const body = Buffer.concat([
    Buffer.from("sfbk", "ascii"),
    list("INFO", [chunk("ifil", Buffer.from([2, 0, 1, 0]))]),
    list("sdta", [chunk("smpl", smpl)]),
    list("pdta", [
      chunk("phdr", Buffer.concat(phdr)),
      chunk("pbag", Buffer.concat(pbag)),
      chunk("pmod", Buffer.alloc(10)),
      chunk("pgen", Buffer.concat(pgen)),
      chunk("inst", inst),
      chunk("ibag", ibag),
      chunk("imod", Buffer.alloc(10)),
      chunk("igen", igen),
      chunk("shdr", shdr),
    ]),
  ]);
  return chunk("RIFF", body);
}

interface TrackInfo {
  id: number;
  instrument?: { id: number; data: Record<string, string> };
}

async function makeMultisamplerTrack(request: APIRequestContext, name: string): Promise<number> {
  const add = await request.post("/api/commands", {
    data: { commands: [{ type: "add_track", name, kind: "instrument", color: null, index: null }] },
  });
  expect(add.ok()).toBe(true);
  const track = (await add.json()).outcomes[0].created[0] as number;
  const set = await request.post("/api/commands", {
    data: {
      commands: [
        { type: "set_instrument", track, kind: "synth.multisampler", name: null },
        { type: "add_midi_clip", track, start: 0, length: 4, name: "Notes" },
      ],
    },
  });
  expect(set.ok()).toBe(true);
  const project = await (await request.get("/api/project")).json();
  const clip = project.clips[project.clips.length - 1].id as number;
  const notes = [60, 64, 67].map((pitch, i) => ({ pitch, start: i, length: 1, velocity: 0.8 }));
  const addNotes = await request.post("/api/commands", { data: { commands: [{ type: "add_notes", clip, notes }] } });
  expect(addNotes.ok()).toBe(true);
  return track;
}

async function projectTrack(request: APIRequestContext, track: number): Promise<TrackInfo | undefined> {
  const project = await (await request.get("/api/project")).json();
  return (project.tracks as TrackInfo[]).find((t) => t.id === track);
}

test("SoundFont presets: copy on drop, play after deletion, list and apply in a new project, undo", async ({ studio: page, request, context }, testInfo) => {
  test.setTimeout(90_000);
  const track = await makeMultisamplerTrack(request, "Lib");

  // The SoundFont lives outside the studio's data dir, in a throwaway folder.
  const tempDir = mkdtempSync(join(tmpdir(), "nervess-sf2-e2e-"));
  const original = join(tempDir, "Pokemon_DPP.sf2");
  const bytes = multiPresetSf2();
  writeFileSync(original, bytes);

  // Drop the file's path on the Multisampler's card in the Device rack.
  const header = page.locator(`[data-testid="track-header"][data-track-id="${track}"]`);
  await expect(header).toBeVisible();
  await header.click({ position: { x: 30, y: 10 } });
  await page.getByRole("tab", { name: /Device rack/ }).click();
  const card = page.locator(".rack-card").first();
  await expect(card).toBeVisible();
  const dt = await page.evaluateHandle((path) => {
    const transfer = new DataTransfer();
    transfer.setData("text/plain", path);
    return transfer;
  }, original);
  await card.dispatchEvent("drop", { dataTransfer: dt });

  // The device points at the library copy, not the original or a staging path.
  const reference = "soundbank:pokemon-dpp/Pokemon_DPP.sf2";
  await expect
    .poll(async () => (await projectTrack(request, track))?.instrument?.data.sf2, { timeout: 8_000 })
    .toBe(reference);
  const device = (await projectTrack(request, track))!.instrument!;
  expect(device.data.sf2.startsWith("soundbank:")).toBe(true);

  // A drop of a file that is not a SoundFont names it once, without its folder, and changes
  // nothing on the device.
  const badPath = join(tempDir, "bad.sf2");
  writeFileSync(badPath, "not a soundfont");
  const badDt = await page.evaluateHandle((path) => {
    const transfer = new DataTransfer();
    transfer.setData("text/plain", path);
    return transfer;
  }, badPath);
  await card.dispatchEvent("drop", { dataTransfer: badDt });
  const badToast = page.locator(".toast").filter({ hasText: "bad.sf2" });
  await expect(badToast).toBeVisible();
  const badText = ((await badToast.locator(".toast-text").textContent()) ?? "").trim();
  expect(badText, "the failed drop names the file once").toBe("bad.sf2: not a SoundFont 2 file");
  expect(badText, "the failed drop does not show the folder").not.toContain(tempDir);
  expect((await projectTrack(request, track))!.instrument!.data.sf2).toBe(reference);
  await badToast.click();
  await expect(badToast).toHaveCount(0);

  // A drop of a path that does not exist names the file once with a plain reason, no folder
  // or OS wording, and changes nothing on the device either.
  const missingPath = join(tempDir, "missing.sf2");
  const missingDt = await page.evaluateHandle((path) => {
    const transfer = new DataTransfer();
    transfer.setData("text/plain", path);
    return transfer;
  }, missingPath);
  await card.dispatchEvent("drop", { dataTransfer: missingDt });
  const missingToast = page.locator(".toast").filter({ hasText: "missing.sf2" });
  await expect(missingToast).toBeVisible();
  const missingText = ((await missingToast.locator(".toast-text").textContent()) ?? "").trim();
  expect(missingText, "the missing drop names the file once with a plain reason").toBe("missing.sf2: no such file");
  expect(missingText, "the missing drop does not show the folder").not.toContain(tempDir);
  expect(missingText, "the missing drop does not show OS error wording").not.toContain("os error");
  expect((await projectTrack(request, track))!.instrument!.data.sf2).toBe(reference);
  await missingToast.click();
  await expect(missingToast).toHaveCount(0);

  // The imported presets are registered as user presets for the Multisampler.
  await expect
    .poll(async () => {
      const presets = (await (await request.get("/api/presets?kind=synth.multisampler")).json()).presets as { name: string }[];
      return presets.map((p) => p.name);
    })
    .toEqual(
      expect.arrayContaining([
        "Pokemon DPP – Ocarina",
        "Pokemon DPP – Flute",
        "Pokemon DPP – Piano (0:0)",
        "Pokemon DPP – Piano (1:0)",
      ]),
    );

  // The library holds the copy under the data dir; deleting the original changes nothing.
  const browse = await (await request.get("/api/files/browse")).json();
  const dataDir = (browse.places as { name: string; path: string }[])
    .find((p) => p.name === "Projects")!
    .path.replace(/\/projects\/?$/, "");
  const copy = join(dataDir, "soundbanks", "banks", "pokemon-dpp", "Pokemon_DPP.sf2");
  expect(existsSync(copy)).toBe(true);
  expect(readFileSync(copy).equals(bytes)).toBe(true);
  unlinkSync(original);
  rmSync(tempDir, { recursive: true, force: true });
  expect((await projectTrack(request, track))!.instrument!.data.sf2).toBe(reference);

  // The project still renders sound without the original.
  const analysis = await (await request.post("/api/render", { data: { from_beats: 0, seconds: 2 } })).json();
  expect(analysis.peak_db).toBeGreaterThan(-100);
  expect(analysis.rms_db).toBeGreaterThan(-100);

  // A new project sees the presets and applies one in a single undoable step.
  expect((await request.post("/api/files/new", { data: {} })).ok()).toBe(true);
  const fresh = await makeMultisamplerTrack(request, "Fresco");
  await expect(page.locator(`[data-testid="track-header"][data-track-id="${fresh}"]`)).toBeVisible();
  await page.locator(`[data-testid="track-header"][data-track-id="${fresh}"]`).click({ position: { x: 30, y: 10 } });
  await page.getByRole("tab", { name: /Presets/ }).click();
  const list = page.getByRole("listbox", { name: "Devices" });
  await expect(list).toBeVisible();

  const search = page.getByRole("searchbox", { name: "Search presets" });
  await search.fill("Ocarina");
  const row = list.locator(".ps-row", { hasText: "Pokemon DPP – Ocarina" });
  await expect(row).toBeVisible();
  await expect(row.locator(".ps-device")).toHaveText("Multisampler");
  await expect(row.locator(".ps-badge")).toHaveText("user");
  // The device filter narrows to the Multisampler presets and Esc clears the search.
  await search.press("Escape");
  await expect(search).toHaveValue("");
  await page.locator('.ps-bar select[aria-label="Device"]').selectOption("synth.multisampler");
  await search.fill("Ocarina");
  await expect(row).toBeVisible();
  await expect(page.locator(".ps-bar .ps-count")).toHaveText("1");

  // Keyboard alone: from Search, Tab to the listbox; ArrowDown selects a row and enables Apply.
  await expect(page.getByRole("button", { name: "Apply" })).toBeDisabled();
  await search.focus();
  let reachedList = false;
  for (let i = 0; i < 8; i++) {
    await page.keyboard.press("Tab");
    if (await list.evaluate((el) => el === document.activeElement)) {
      reachedList = true;
      break;
    }
  }
  expect(reachedList).toBe(true);
  await page.keyboard.press("ArrowDown");
  await expect(row).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("button", { name: "Apply" })).toBeEnabled();
  // The listbox points assistive tech at the row the keyboard cursor is on.
  const active = await list.getAttribute("aria-activedescendant");
  expect(active, "the listbox names the cursor row").toMatch(/^ps-opt-\d+$/);
  const activeRow = page.locator(`[id="${active}"]`);
  await expect(activeRow).toBeVisible();
  await expect(activeRow).toHaveAttribute("aria-selected", "true");
  await expect(activeRow).toHaveAttribute("role", "option");

  // A refused apply shows the error and leaves the device as it was.
  await page.route(
    "**/api/presets/apply",
    (route) =>
      route.fulfill({
        status: 422,
        contentType: "application/json",
        body: JSON.stringify({ error: "preset cannot load: its SoundFont copy is gone" }),
      }),
    { times: 1 },
  );
  await page.getByRole("button", { name: "Apply" }).click();
  await expect(page.getByRole("alert").filter({ hasText: "SoundFont copy is gone" })).toBeVisible();
  expect((await projectTrack(request, fresh))?.instrument?.data.sf2 ?? "").toBe("");
  // Dismiss the error toast before the later layout screenshots.
  await page.locator(".toast").click();
  await expect(page.getByRole("alert").filter({ hasText: "SoundFont copy is gone" })).toHaveCount(0);

  // Enter on a row's favourite star toggles the favourite only: it does not also apply the row.
  let starApplies = 0;
  await page.route("**/api/presets/apply", async (route) => {
    starApplies += 1;
    await route.continue();
  });
  const starButton = row.locator(".ps-star");
  const pressedBefore = await starButton.getAttribute("aria-pressed");
  await starButton.focus();
  await page.keyboard.press("Enter");
  await expect(starButton).toHaveAttribute("aria-pressed", pressedBefore === "true" ? "false" : "true");
  expect((await projectTrack(request, fresh))?.instrument?.data.sf2 ?? "", "Enter on the star leaves the device alone").toBe("");
  expect(starApplies, "Enter on the star sends no apply").toBe(0);
  await page.keyboard.press("Enter");
  await expect(starButton).toHaveAttribute("aria-pressed", pressedBefore ?? "false");
  await page.unroute("**/api/presets/apply");

  // Enter on the listbox itself still applies the cursor row.
  await list.focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect
    .poll(async () => (await projectTrack(request, fresh))?.instrument?.data.sf2 ?? "", { timeout: 5_000 })
    .toBe(reference);
  await page.keyboard.press("Control+z");
  await expect
    .poll(async () => (await projectTrack(request, fresh))?.instrument?.data.sf2 ?? "")
    .toBe("");

  // Apply for real with the keyboard: End selects the row, focus Apply, press Enter.
  await list.focus();
  await page.keyboard.press("End");
  await expect(row).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("button", { name: "Apply" })).toBeEnabled();
  await page.getByRole("button", { name: "Apply" }).focus();
  await page.keyboard.press("Enter");
  await expect
    .poll(async () => (await projectTrack(request, fresh))?.instrument?.data.sf2, { timeout: 5_000 })
    .toBe(reference);
  const loaded = (await projectTrack(request, fresh))!.instrument!;
  expect(loaded.data.sf2_preset).toBe("0:1");
  const withBank = await (await request.get("/api/project")).json();
  expect(withBank.soundbanks.map((b: { id: string }) => b.id)).toContain("pokemon-dpp");

  // One Ctrl+Z restores the device and the project's links.
  await page.keyboard.press("Control+z");
  await expect
    .poll(async () => {
      const p = await (await request.get("/api/project")).json();
      const d = (p.tracks as TrackInfo[]).find((t) => t.id === fresh)?.instrument?.data ?? {};
      const banks = Array.isArray(p.soundbanks) ? (p.soundbanks as unknown[]).length : 0;
      return { sf2: d.sf2 ?? "", banks };
    })
    .toEqual({ sf2: "", banks: 0 });

  // Double-clicking Apply sends one request and adds one undo step; one Ctrl+Z restores state.
  await expect(row).toBeVisible();
  await list.focus();
  await page.keyboard.press("End");
  await expect(row).toHaveAttribute("aria-selected", "true");
  const revBefore = (await (await request.get("/api/project")).json()).revision as number;
  let applyHits = 0;
  await page.route("**/api/presets/apply", async (route) => {
    applyHits += 1;
    await new Promise((resolve) => setTimeout(resolve, 250));
    await route.continue();
  });
  await page.getByRole("button", { name: "Apply" }).dblclick();
  await expect
    .poll(async () => (await projectTrack(request, fresh))?.instrument?.data.sf2 ?? "", { timeout: 5_000 })
    .toBe(reference);
  await expect
    .poll(async () => (await (await request.get("/api/project")).json()).revision as number, { timeout: 5_000 })
    .toBe(revBefore + 1);
  expect(applyHits, "double-click sent one apply").toBe(1);
  await expect(page.getByRole("button", { name: "Apply" })).toBeEnabled();
  await page.unroute("**/api/presets/apply");
  await page.keyboard.press("Control+z");
  await expect
    .poll(async () => {
      const p = await (await request.get("/api/project")).json();
      const d = (p.tracks as TrackInfo[]).find((t) => t.id === fresh)?.instrument?.data ?? {};
      const banks = Array.isArray(p.soundbanks) ? (p.soundbanks as unknown[]).length : 0;
      return { sf2: d.sf2 ?? "", banks };
    })
    .toEqual({ sf2: "", banks: 0 });

  // A second SoundFont with a very long bank name, to prove long imported rows stay in the panel.
  await makeMultisamplerTrack(request, "LongHost");
  const longDir = mkdtempSync(join(tmpdir(), "nervess-sf2-long-"));
  const longStem = `Long_imported_bank_${"a".repeat(140)}`;
  const longFile = join(longDir, `${longStem}.sf2`);
  writeFileSync(longFile, multiPresetSf2(15_000));
  const longRes = await request.post("/api/soundfonts/library", {
    data: { device: "LongHost", path: longFile },
  });
  expect(longRes.ok()).toBe(true);
  const longReply = await longRes.json();
  const longId = longReply.soundbank.id as string;
  expect(longId.length).toBeGreaterThan(0);
  rmSync(longDir, { recursive: true, force: true });
  // Returning focus reloads the presets from the server: the long bank shows up.
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await search.fill("Ocarina");
  const longRow = list.locator(".ps-row", { hasText: "Long imported bank" });
  await expect(longRow).toBeVisible();
  await expect(row).toBeVisible();

  const layout = () =>
    page.evaluate(() => {
      const panel = document.querySelector(".panel.ps") as HTMLElement;
      const listEl = document.querySelector(".ps-list") as HTMLElement;
      const rows = [...listEl.querySelectorAll(".ps-row")] as HTMLElement[];
      const longRowEl = rows.find((r) => (r.textContent ?? "").includes("Long imported bank"))!;
      const cat = longRowEl.querySelector(".ps-cat") as HTMLElement;
      const r = (el: HTMLElement) => el.getBoundingClientRect();
      const cs = getComputedStyle(cat);
      return {
        panelWidth: r(panel).width,
        panelBottom: r(panel).bottom,
        listClient: listEl.clientWidth,
        listScroll: listEl.scrollWidth,
        listLeft: r(listEl).left,
        listRight: r(listEl).right,
        docScroll: document.documentElement.scrollWidth,
        innerWidth: window.innerWidth,
        rows: rows.map((el) => ({
          left: r(el).left,
          right: r(el).right,
          text: (el.textContent ?? "").slice(0, 24),
        })),
        longRowLeft: r(longRowEl).left,
        longRowRight: r(longRowEl).right,
        longName: (longRowEl.querySelector(".ps-name")?.textContent ?? "").length,
        footButtons: ([...document.querySelectorAll(".ps-foot button")] as HTMLElement[]).map((el) => ({
          left: r(el).left,
          right: r(el).right,
          bottom: r(el).bottom,
          height: r(el).height,
          text: (el.textContent ?? "").trim(),
        })),
        cat: {
          right: r(cat).right,
          textLen: (cat.textContent ?? "").length,
          overflow: cs.overflow,
          textOverflow: cs.textOverflow,
          clientWidth: cat.clientWidth,
        },
      };
    });
  const checkLayout = async (label: string) => {
    const m = await layout();
    expect(m.panelWidth, `${label}: Presets panel has real width`).toBeGreaterThan(250);
    expect(m.listClient, `${label}: list has real width`).toBeGreaterThan(0);
    expect(m.listScroll, `${label}: list has no horizontal overflow`).toBeLessThanOrEqual(m.listClient + 1);
    expect(m.docScroll, `${label}: page has no sideways scroll`).toBeLessThanOrEqual(m.innerWidth + 1);
    expect(m.rows.length, `${label}: rows are rendered`).toBeGreaterThanOrEqual(2);
    for (const rowBox of m.rows) {
      expect(rowBox.left, `${label}: ${rowBox.text} starts inside the viewport`).toBeGreaterThanOrEqual(-1);
      expect(rowBox.right, `${label}: ${rowBox.text} ends inside the viewport`).toBeLessThanOrEqual(
        m.innerWidth + 1,
      );
    }
    expect(m.longRowLeft).toBeGreaterThanOrEqual(m.listLeft - 1);
    expect(m.longRowRight).toBeLessThanOrEqual(m.listRight + 1);
    expect(m.longRowRight).toBeLessThanOrEqual(m.innerWidth + 1);
    expect(m.longName, `${label}: long preset row name is rendered`).toBeGreaterThan(20);
    expect(m.cat.textLen, `${label}: the long bank category is rendered`).toBeGreaterThan(100);
    expect(m.cat.overflow, `${label}: category clips`).toBe("hidden");
    expect(m.cat.textOverflow, `${label}: category ellipsizes`).toBe("ellipsis");
    expect(m.cat.right, `${label}: category stays inside the list`).toBeLessThanOrEqual(m.listRight + 1);
    expect(m.cat.clientWidth, `${label}: category has width`).toBeGreaterThan(0);
    expect(m.footButtons.length, `${label}: footer actions are present`).toBeGreaterThanOrEqual(3);
    for (const b of m.footButtons) {
      expect(b.left, `${label}: ${b.text} starts inside the viewport`).toBeGreaterThanOrEqual(-1);
      expect(b.right, `${label}: ${b.text} ends inside the viewport`).toBeLessThanOrEqual(m.innerWidth + 1);
      expect(b.bottom, `${label}: ${b.text} stays inside the panel`).toBeLessThanOrEqual(m.panelBottom + 1);
      expect(b.height, `${label}: ${b.text} is not wrapped or clipped`).toBeLessThanOrEqual(32);
    }
  };

  // Desktop 1600, dark.
  await checkLayout("1600 dark");
  await shot(page, testInfo, "presets-1600-dark-long");

  // Both wide side panes are open on the desktop window; narrowing hides them transiently.
  await expect(page.locator("aside.side-pane")).toHaveCount(2);

  // Resizing while typing in the Presets search keeps focus and keystrokes in the centre.
  await search.focus();
  await search.fill("Oc");
  // 390 dark: the Presets panel is full width and rows (the long one included) fit inside it.
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.locator("aside.side-pane")).toHaveCount(0);
  await expect(page.locator("button.side-rail")).toHaveCount(2);
  await expect(search, "390: resizing keeps focus in the Presets search").toBeFocused();
  await page.keyboard.type("arina");
  await expect(search, "390: typing continues in the centre after resizing").toHaveValue("Ocarina");
  const savedWhileNarrow = await page.evaluate(
    () => JSON.parse(localStorage.getItem("nervess.ui.v1") ?? "{}") as { browserOpen?: boolean; logOpen?: boolean },
  );
  expect(savedWhileNarrow.browserOpen, "390: the saved wide browser pane stays open while narrow").toBe(true);
  expect(savedWhileNarrow.logOpen, "390: the saved wide log pane stays open while narrow").toBe(true);
  await expect(page.locator(".panel.ps")).toBeVisible();
  await checkLayout("390 dark");
  await shot(page, testInfo, "presets-390-dark");

  // At a phone width a side pane opens over the centre as a drawer (never display:none), takes
  // focus, traps Tab inside, closes on Escape and returns focus to its rail; closing gives the
  // Presets panel its width back.
  const browserRail = page.locator('button.side-rail[title^="Show browser"]');
  await list.focus();
  await page.keyboard.press("ArrowDown");
  const revisionBeforeDrawer = (await (await request.get("/api/project")).json()).revision as number;
  await page.keyboard.press("F8");
  const drawer = page.locator('.side-pane[data-scope="browser"]');
  await expect(drawer).toBeVisible();
  const drawerClose = drawer.locator(".pane-close");
  await expect(drawerClose, "390: opening the drawer focuses its close button").toBeFocused();
  expect(
    await drawer.evaluate((el) => el.contains(document.activeElement)),
    "390: focus moves into the drawer",
  ).toBe(true);
  expect(
    await page.locator(".studio-centre").evaluate((el) => (el as HTMLElement).inert),
    "390: the covered centre is inert",
  ).toBe(true);
  expect(
    await page.locator(".studio-centre").getAttribute("aria-hidden"),
    "390: the covered centre is hidden from assistive tech",
  ).toBe("true");
  const closeRing = await drawerClose.evaluate((el) => {
    const cs = getComputedStyle(el);
    return { style: cs.outlineStyle, width: parseFloat(cs.outlineWidth) };
  });
  expect(closeRing.style, "390: the focused close button shows a focus ring").not.toBe("none");
  expect(closeRing.width, "390: the focus ring has width").toBeGreaterThan(0);
  for (let i = 0; i < 10; i++) {
    await page.keyboard.press("Tab");
    expect(
      await drawer.evaluate((el) => el.contains(document.activeElement)),
      `390: Tab ${i + 1} stays inside the drawer`,
    ).toBe(true);
  }
  await page.keyboard.press("Shift+Tab");
  expect(
    await drawer.evaluate((el) => el.contains(document.activeElement)),
    "390: Shift+Tab stays inside the drawer",
  ).toBe(true);
  await page.keyboard.press("Escape");
  await expect(drawer, "390: Escape closes the drawer from inside").toHaveCount(0);
  await expect(browserRail, "390: closing returns focus to the browser rail").toBeFocused();
  await page.keyboard.press("F8");
  await expect(drawer, "390: F8 reopens the drawer from the rail").toBeVisible();
  await expect(drawerClose, "390: reopening focuses the drawer again").toBeFocused();
  await page.keyboard.press("Enter");
  await expect(drawer, "390: Enter on the drawer close button closes it").toHaveCount(0);
  expect(
    (await (await request.get("/api/project")).json()).revision as number,
    "390: Enter with the drawer open does not apply the covered preset",
  ).toBe(revisionBeforeDrawer);
  await browserRail.click();
  await expect(drawer, "390: the rail reopens the drawer").toBeVisible();
  await expect(drawerClose).toBeFocused();
  const drawerBox = await page.evaluate(() => {
    const pane = document.querySelector('.side-pane[data-scope="browser"]') as HTMLElement;
    const main = document.querySelector(".studio-main") as HTMLElement;
    const r = pane.getBoundingClientRect();
    const m = main.getBoundingClientRect();
    return {
      display: getComputedStyle(pane).display,
      width: r.width,
      left: r.left,
      right: r.right,
      top: r.top,
      bottom: r.bottom,
      mainTop: m.top,
      mainBottom: m.bottom,
    };
  });
  expect(drawerBox.display, "390: the opened pane is shown").not.toBe("none");
  expect(drawerBox.width, "390: the pane drawer has real width").toBeGreaterThan(250);
  expect(drawerBox.left, "390: the drawer starts inside the viewport").toBeGreaterThanOrEqual(-1);
  expect(drawerBox.right, "390: the drawer ends inside the viewport").toBeLessThanOrEqual(391);
  expect(Math.abs(drawerBox.top - drawerBox.mainTop), "390: the drawer covers the area below the transport").toBeLessThanOrEqual(1);
  expect(Math.abs(drawerBox.bottom - drawerBox.mainBottom), "390: the drawer covers the area above the status line").toBeLessThanOrEqual(1);
  await shot(page, testInfo, "presets-390-browser-drawer");
  // Clicking a blank part of the drawer focuses the aside itself; Tab and Shift+Tab still stay
  // inside the drawer and Escape still closes it.
  const blankPoint = await drawer.evaluate((el) => {
    const r = el.getBoundingClientRect();
    const focusable =
      'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
    let fallback: { x: number; y: number } | null = null;
    for (let y = r.top + 2; y < r.bottom; y += 2) {
      for (let x = r.left + 2; x < r.right; x += 2) {
        const hit = document.elementFromPoint(x, y);
        if (!hit || !el.contains(hit)) continue;
        if (hit === el) return { x, y };
        // A non-focusable child inside the aside also clicks on the blank drawer body.
        if (!fallback && hit.closest("[tabindex]") === el && !hit.closest(focusable)) fallback = { x, y };
      }
    }
    return fallback;
  });
  expect(blankPoint, "390: the drawer has a blank area to click").not.toBeNull();
  await page.mouse.click(blankPoint!.x, blankPoint!.y);
  expect(
    await drawer.evaluate((el) => document.activeElement === el),
    "390: a blank click inside the drawer focuses the drawer itself",
  ).toBe(true);
  await page.keyboard.press("Shift+Tab");
  expect(
    await drawer.evaluate((el) => el.contains(document.activeElement)),
    "390: Shift+Tab from the drawer itself stays inside the drawer",
  ).toBe(true);
  await page.keyboard.press("Tab");
  expect(
    await drawer.evaluate((el) => el.contains(document.activeElement)),
    "390: Tab from the drawer itself stays inside the drawer",
  ).toBe(true);
  await expect(page.locator(".tp-help"), "390: focus stays off the transport bar").not.toBeFocused();
  await page.evaluate(() => {
    (document.querySelector('.side-pane[data-scope="browser"]') as HTMLElement | null)?.focus();
  });
  await page.keyboard.press("Escape");
  await expect(drawer, "390: Escape closes the drawer after a blank click").toHaveCount(0);
  await expect(browserRail, "390: closing after a blank click returns focus to the browser rail").toBeFocused();
  await browserRail.click();
  await expect(drawer).toBeVisible();
  await expect(drawerClose).toBeFocused();
  await drawerClose.click();
  await expect(drawer).toHaveCount(0);
  await expect(browserRail, "390: the close button returns focus to the browser rail").toBeFocused();
  await expect(page.locator(".panel.ps")).toBeVisible();
  await checkLayout("390 after the drawer");

  // Switching from the browser drawer to the action log drawer with F10 focuses the log drawer;
  // Escape closes it and returns focus to its rail, and the reverse swap works too.
  await page.keyboard.press("F8");
  await expect(drawerClose).toBeFocused();
  await page.keyboard.press("F10");
  const logDrawer = page.locator('.side-pane[data-scope="log"]');
  const logClose = logDrawer.locator(".pane-close");
  await expect(drawer, "390: F10 closes the browser drawer").toHaveCount(0);
  await expect(logDrawer, "390: F10 opens the action log drawer").toBeVisible();
  await expect(logClose, "390: F10 swap focuses the log drawer").toBeFocused();
  await page.keyboard.press("Escape");
  await expect(logDrawer, "390: Escape closes the log drawer after the swap").toHaveCount(0);
  await expect(
    page.locator('button.side-rail[title^="Show action log"]'),
    "390: Escape returns focus to the log rail after the swap",
  ).toBeFocused();
  await page.keyboard.press("F10");
  await expect(logClose, "390: F10 reopens the log drawer focused").toBeFocused();
  await page.keyboard.press("F8");
  await expect(drawer, "390: F8 swaps to the browser drawer").toBeVisible();
  await expect(drawerClose, "390: F8 swap focuses the browser drawer").toBeFocused();
  await page.keyboard.press("Escape");
  await expect(drawer, "390: Escape closes the browser drawer after the reverse swap").toHaveCount(0);
  await expect(browserRail, "390: Escape returns focus to the browser rail after the reverse swap").toBeFocused();
  await expect(page.locator(".panel.ps")).toBeVisible();
  await checkLayout("390 after the drawer");

  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+k");
  await page.keyboard.type("Theme: Daylight");
  await page.keyboard.press("Enter");
  await expect.poll(() => page.evaluate(() => document.documentElement.dataset.theme)).toBe("daylight");
  await expect(longRow).toBeVisible();
  await checkLayout("390 light");
  await shot(page, testInfo, "presets-390-light");

  // Desktop light too, then back to graphite and the desktop viewport. Widening restores the
  // side panes the wide window had open before it narrowed.
  await page.setViewportSize({ width: 1600, height: 1000 });
  await expect(page.locator("aside.side-pane"), "1600: widening restores the saved side panes").toHaveCount(2);
  await expect(longRow).toBeVisible();
  await checkLayout("1600 light");
  await shot(page, testInfo, "presets-1600-light-long");
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+Alt+T");
  await expect.poll(() => page.evaluate(() => document.documentElement.dataset.theme ?? "graphite")).toBe("graphite");

  // A narrow desktop window (700 px) keeps the side panes usable: they open and close, not hidden.
  await page.setViewportSize({ width: 700, height: 900 });
  await expect(page.locator("aside.side-pane"), "700: narrowing closes both panes transiently").toHaveCount(0);
  await expect(page.locator("button.side-rail")).toHaveCount(2);
  await checkLayout("700 narrow desktop");
  await page.locator(".ps-list").focus();
  await page.keyboard.press("F8");
  await expect(page.locator('.side-pane[data-scope="browser"]')).toBeVisible();
  await shot(page, testInfo, "presets-700-browser-drawer");
  await page.keyboard.press("F8");
  await expect(page.locator('.side-pane[data-scope="browser"]')).toHaveCount(0);
  await expect(page.locator(".panel.ps")).toBeVisible();
  await shot(page, testInfo, "presets-700");
  await page.setViewportSize({ width: 1600, height: 1000 });
  await expect(page.locator("aside.side-pane"), "1600: widening from 700 restores both panes").toHaveCount(2);
  const savedWide = await page.evaluate(() => JSON.parse(localStorage.getItem("nervess.ui.v1") ?? "{}"));
  expect(savedWide.browserOpen, "1600: the restored browser pane is saved").toBe(true);
  expect(savedWide.logOpen, "1600: the restored log pane is saved").toBe(true);

  // A page reloaded at 1600 keeps the saved wide layout.
  const reloaded = await context.newPage();
  await reloaded.goto("/");
  await expect(reloaded.locator("aside.side-pane"), "reload keeps the wide panes open").toHaveCount(2);
  await reloaded.reload();
  await expect(reloaded.locator("aside.side-pane"), "reloading at 1600 keeps the wide panes open").toHaveCount(2);
  const savedReloaded = await reloaded.evaluate(
    () => JSON.parse(localStorage.getItem("nervess.ui.v1") ?? "{}") as { browserOpen?: boolean; logOpen?: boolean },
  );
  expect(savedReloaded.browserOpen, "1600 reload: the browser pane stayed saved open").toBe(true);
  expect(savedReloaded.logOpen, "1600 reload: the log pane stayed saved open").toBe(true);
  await reloaded.close();

  // A fresh page opening narrow with that saved wide layout keeps it for when it widens.
  const narrowPage = await context.newPage();
  await narrowPage.addInitScript(() => localStorage.setItem("nervess.welcome.seen", "1"));
  await narrowPage.setViewportSize({ width: 390, height: 844 });
  await narrowPage.goto("/");
  await expect(narrowPage.locator("aside.side-pane"), "390 load: panes stay closed as drawers").toHaveCount(0);
  await expect(narrowPage.locator("button.side-rail")).toHaveCount(2);
  const activeOnNarrowLoad = await narrowPage.evaluate(
    () => (document.activeElement as HTMLElement | null)?.className ?? "",
  );
  expect(activeOnNarrowLoad, "390 load: focus is not stolen to a side rail").not.toContain("side-rail");
  await narrowPage.keyboard.press("F8");
  const narrowDrawer = narrowPage.locator('.side-pane[data-scope="browser"]');
  await expect(narrowDrawer, "390 load: F8 opens the browser drawer").toBeVisible();
  await expect(narrowDrawer.locator(".pane-close"), "390 load: the opened drawer takes focus").toBeFocused();
  await narrowPage.keyboard.press("Escape");
  await expect(narrowPage.locator("aside.side-pane"), "390 load: Escape closes the drawer").toHaveCount(0);
  const savedOnNarrow = await narrowPage.evaluate(
    () => JSON.parse(localStorage.getItem("nervess.ui.v1") ?? "{}") as { browserOpen?: boolean; logOpen?: boolean },
  );
  expect(savedOnNarrow.browserOpen, "390: drawer toggles keep the saved wide browser pane open").toBe(true);
  expect(savedOnNarrow.logOpen, "390: drawer toggles keep the saved wide log pane open").toBe(true);
  // Reloading while narrow keeps that saved wide layout for when the window widens.
  await narrowPage.reload();
  await expect(narrowPage.locator("aside.side-pane"), "390 reload: panes stay closed as drawers").toHaveCount(0);
  await expect(narrowPage.locator("button.side-rail")).toHaveCount(2);
  const savedAfterReload = await narrowPage.evaluate(
    () => JSON.parse(localStorage.getItem("nervess.ui.v1") ?? "{}") as { browserOpen?: boolean; logOpen?: boolean },
  );
  expect(savedAfterReload.browserOpen, "390 reload: the saved wide browser pane stayed open").toBe(true);
  expect(savedAfterReload.logOpen, "390 reload: the saved wide log pane stayed open").toBe(true);
  await narrowPage.setViewportSize({ width: 1600, height: 1000 });
  await expect(narrowPage.locator("aside.side-pane"), "390 reload then 1600: saved panes come back").toHaveCount(2);
  await expect(narrowPage.locator("button.side-rail")).toHaveCount(0);
  const savedAfterWiden = await narrowPage.evaluate(
    () => JSON.parse(localStorage.getItem("nervess.ui.v1") ?? "{}") as { browserOpen?: boolean; logOpen?: boolean },
  );
  expect(savedAfterWiden.browserOpen, "1600: the restored browser pane is saved").toBe(true);
  expect(savedAfterWiden.logOpen, "1600: the restored log pane is saved").toBe(true);
  await narrowPage.close();

  // Clean up the imported banks so other tests sharing the data dir start clean.
  await request.post("/api/soundbanks/remove_soundbank", { data: { id: "pokemon-dpp" } });
  await request.post("/api/soundbanks/remove_soundbank", { data: { id: longId } });
});
