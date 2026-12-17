// Choosing a SoundFont in the soundbank library for a new Multisampler track loads it on that
// track: another track that already has a Multisampler keeps its own SoundFont.
//
// The library is global to the studio's data dir, so the test writes a tiny valid SoundFont
// (two presets, one sine sample) and links it in through the library's own route first.

import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, expectProject, project, test } from "./fixtures";

const bytes = (v: number[]) => new Uint8Array(v);
const u16 = (v: number) => bytes([v & 0xff, (v >> 8) & 0xff]);
const i16 = (v: number) => bytes([v & 0xff, (v >> 8) & 0xff]);
const u32 = (v: number) => bytes([v & 0xff, (v >>> 8) & 0xff, (v >>> 16) & 0xff, (v >>> 24) & 0xff]);
const ascii = (s: string) => bytes([...s].map((c) => c.charCodeAt(0)));
const concat = (...parts: Uint8Array[]) => {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
};
const chunk = (id: string, body: Uint8Array) => concat(ascii(id), u32(body.length), body, body.length % 2 ? bytes([0]) : bytes([]));
const list = (id: string, parts: Uint8Array[]) => chunk("LIST", concat(ascii(id), ...parts));
const name = (n: string) => {
  const b = new Uint8Array(20);
  b.set(ascii(n));
  return b;
};
const gen = (op: number, amount: number) => concat(u16(op), i16(amount));
const range = (op: number, lo: number, hi: number) => concat(u16(op), bytes([lo, hi]));
const preset = (n: string, program: number, bag: number) => concat(name(n), u16(program), u16(0), u16(bag), new Uint8Array(12));

/** A SoundFont 2 file: one 1000-frame sine sample (root 69, looped 100..900), one instrument
 *  with two key zones, and two presets ("Test" 0:5 first, "Ocarina" 0:6). */
function tinySf2(): Buffer {
  const sample = new Uint8Array((1000 + 46) * 2);
  const view = new DataView(sample.buffer);
  for (let i = 0; i < 1000 + 46; i++) {
    const x = i < 1000 ? Math.sin((i / 1000) * 10 * 2 * Math.PI) * 16_000 : 0;
    view.setInt16(i * 2, Math.trunc(x), true);
  }
  const phdr = concat(
    preset("Test", 5, 0),
    preset("Ocarina", 6, 1),
    concat(name("EOP"), new Uint8Array(4), u16(2), new Uint8Array(12)),
  );
  // The reader takes every 4-byte record's first word as the generator index.
  const pbag = concat(u16(0), u16(0), u16(1), u16(0), u16(2), u16(0));
  const pgen = concat(gen(41, 0), gen(41, 0), gen(0, 0));
  const inst = concat(name("Inst"), u16(0), name("EOI"), u16(3));
  const ibag = concat(u16(0), u16(0), u16(1), u16(0), u16(4), u16(0), u16(9), u16(0));
  const igen = concat(
    gen(54, 1), // global: loop
    range(43, 0, 63),
    gen(38, 0), // 1 s release
    gen(53, 0),
    range(43, 64, 127),
    gen(51, 12),
    gen(48, 60), // 6 dB down
    gen(57, 2),
    gen(53, 0),
    gen(0, 0),
  );
  const shdr = concat(
    name("sine"),
    u32(0),
    u32(1000),
    u32(100),
    u32(900),
    u32(44_100),
    bytes([69, 0]),
    u16(0),
    u16(1),
    name("EOS"),
    new Uint8Array(26),
  );
  const body = concat(
    ascii("sfbk"),
    list("INFO", [chunk("ifil", bytes([2, 0, 1, 0]))]),
    list("sdta", [chunk("smpl", sample)]),
    list("pdta", [
      chunk("phdr", phdr),
      chunk("pbag", pbag),
      chunk("pmod", new Uint8Array(10)),
      chunk("pgen", pgen),
      chunk("inst", inst),
      chunk("ibag", ibag),
      chunk("imod", new Uint8Array(10)),
      chunk("igen", igen),
      chunk("shdr", shdr),
    ]),
  );
  return Buffer.from(chunk("RIFF", body));
}

test("a SoundFont chosen for a new Multisampler track loads on that track, not another", async ({ studio: page, request }) => {
  // The flow links a bank from disk, builds three tracks and walks two panels.
  test.setTimeout(120_000);
  const dir = mkdtempSync(join(tmpdir(), "nervess-e2e-sf2-"));
  const file = "e2e-mario-bank.sf2";
  writeFileSync(join(dir, file), tinySf2());
  let bank: { id: string; file: string; state: string } | null = null;
  try {
    const added = await request.post("/api/soundbanks/add_soundbank", {
      data: { path: join(dir, file), name: "Tiny Bank", licence_id: "CC0-1.0" },
    });
    expect(added.ok(), await added.text()).toBe(true);
    bank = (await added.json()).soundbank;
    expect(bank!.state).toBe("linked");
    expect(bank!.file).toBe(file);
    expect(bank!.id).toBeTruthy();

    const post = async (commands: object[]) =>
      ((await (await request.post("/api/commands", { data: { commands } })).json()).outcomes as { created: number[] }[]).map((o) => o.created[0]);
    // Three tracks, the third one a Multisampler that already plays another SoundFont.
    await post([
      { type: "add_track", name: "Lead", kind: "instrument" },
      { type: "add_track", name: "Pad", kind: "instrument" },
      { type: "add_track", name: "Ocarina", kind: "instrument" },
    ]);
    const p0 = await project(request);
    const track3 = p0.tracks[2];
    await post([{ type: "set_instrument", track: track3.id, kind: "synth.multisampler" }]);
    let p = await project(request);
    const oldDevice = p.tracks[2].instrument!.id;
    await post([{ type: "set_device_data", device: oldDevice, key: "sf2", value: "/fonts/Pokemon_DPP.sf2" }]);

    // The user selects Track 3's Multisampler in the rack.
    await page.getByRole("tab", { name: /Device rack/ }).click();
    await page.locator(`[data-testid="track-header"][data-track-id="${track3.id}"]`).click({ position: { x: 30, y: 10 } });
    const oldCard = page.locator(".rack .rack-card").first();
    await expect(oldCard.locator(".rack-card-name")).toHaveText(/Multisampler/i);
    await oldCard.locator(".rack-card-name").click();

    // Then adds Track 6 and selects it: its rack has no instrument yet.
    const [track6] = await post([{ type: "add_track", name: "Solo", kind: "instrument" }]);
    await page.locator(`[data-testid="track-header"][data-track-id="${track6}"]`).click({ position: { x: 30, y: 10 } });
    const rackTarget = page.getByRole("combobox", { name: "Show the devices of" });
    await expect(rackTarget).toHaveValue(String(track6));
    await page.locator(".rack").getByRole("button", { name: "+ Instrument" }).click();
    await page.getByPlaceholder("Search instruments…").fill("Multisampler");
    await page.locator(".w-picker-item", { hasText: "Multisampler" }).first().click();
    p = await expectProject(
      request,
      (q) => q.tracks.find((t) => t.id === track6)?.instrument?.kind === "synth.multisampler",
      "Track 6 has a Multisampler",
    );
    const newDevice = p.tracks.find((t) => t.id === track6)!.instrument!.id;

    // Editing Track 6 kept Track 6 selected: the rack did not snap back to the old device's track.
    await expect(rackTarget).toHaveValue(String(track6));
    await expect(page.locator(".rack .rack-card").first().locator(".rack-card-name")).toHaveText(/Multisampler/i);

    // Choose the bank (and its second preset) in the Soundbanks panel, then use it on Track 6.
    await page.getByTestId("browser-tab-soundbanks").click();
    const row = page.locator(".sbk-row", { hasText: "Tiny Bank" }).first();
    await expect(row).toBeVisible();
    await row.click();
    const detail = page.getByTestId("soundbank-detail");
    await expect(detail).toBeVisible();
    const preset = detail.getByRole("combobox", { name: "SoundFont preset" });
    await expect(preset).toBeVisible();
    await preset.selectOption({ label: "Ocarina" });
    const use = detail.getByRole("button", { name: "Use on Solo" });
    await expect(use).toBeEnabled();
    await use.click();

    // Track 6's Multisampler points at the bank, with its preset; Track 3's is untouched.
    const link = `soundbank:${bank!.id}/${file}`;
    p = await expectProject(
      request,
      (q) => q.tracks.find((t) => t.id === track6)?.instrument?.data.sf2 === link,
      "Track 6's Multisampler points at the bank",
    );
    const device6 = p.tracks.find((t) => t.id === track6)!.instrument!;
    expect(device6.id).toBe(newDevice);
    expect(device6.data.sf2).toBe(link);
    expect(device6.data.sf2_preset).toBe("Ocarina");
    const device3 = p.tracks.find((t) => t.id === track3.id)!.instrument!;
    expect(device3.id).toBe(oldDevice);
    expect(device3.data.sf2).toBe("/fonts/Pokemon_DPP.sf2");
    expect(p.soundbanks?.some((l) => l.id === bank!.id)).toBe(true);
  } finally {
    if (bank) await request.post("/api/soundbanks/remove_soundbank", { data: { id: bank.id } }).catch(() => undefined);
    rmSync(dir, { recursive: true, force: true });
  }
});
