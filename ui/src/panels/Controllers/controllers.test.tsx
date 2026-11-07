import { afterEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { api, dispatchMessage, midiIn } from "../../api/client";
import type { ControllersStatus, ControllerStatus, IoStatus, ProfileSummary } from "../../api/types";
import { ControllerCard, Ports } from "./index";
import { AUTO, controlCounts, knobsTitle, NONE, recentFor, scriptChoice, scriptOptions, scriptValue } from "./model";

const keylab: ProfileSummary = {
  id: "arturia.keylab_mk2", name: "KeyLab mkII", vendor: "Arturia", protocol: "midi",
  knobs: 9, faders: 9, pads: 16, buttons: ["play", "stop", "track_next"], notes: "Use the DAW preset.",
};
const mackie: ProfileSummary = { id: "mackie.mcu", name: "Mackie Control", vendor: "Mackie", protocol: "mackie", knobs: 8, faders: 9, pads: 0, buttons: [], notes: "" };
const scripts = [keylab, mackie];

const detected: ControllerStatus = {
  port: "midi:KeyLab", script: keylab.id, assigned: false,
  view: { profile: keylab.id, device: "Poly", page: 1, pages: 3, takeover: "pickup", knobs: [{ index: 0, label: "Cutoff", position: 0.25, following: true }, { index: 1, label: "Reso", position: 1, following: false }], faders: ["Bass", "Keys"] },
};

describe("Controllers model", () => {
  it("maps the picker to the assign body and back", () => {
    expect(scriptValue(detected)).toBe(AUTO);
    expect(scriptValue({ ...detected, assigned: true })).toBe(keylab.id);
    expect(scriptValue({ ...detected, assigned: true, script: null })).toBe(NONE);
    expect(scriptChoice(AUTO)).toBe("auto");
    expect(scriptChoice(NONE)).toBeNull();
    expect(scriptChoice(mackie.id)).toBe(mackie.id);
    const opts = scriptOptions(scripts, detected);
    expect(opts.map((o) => o.value)).toEqual([AUTO, keylab.id, mackie.id, NONE]);
    expect(opts[0].label).toBe("Auto-detect: Arturia KeyLab mkII");
    expect(opts[2].label).toBe("Mackie Control");
  });

  it("sums up controls, pages and a port's recent messages", () => {
    expect(controlCounts(keylab)).toBe("9 knobs · 9 faders · 16 pads · 3 buttons");
    expect(controlCounts(mackie)).toBe("8 knobs · 9 faders");
    expect(knobsTitle(detected.view!)).toBe("Poly · page 2/3");
    expect(knobsTitle({ ...detected.view!, device: null })).toBe("Track pans (no device focused)");
    const recent = [
      { port: "a", kind: "cc", channel: 0, number: 1, value: 1 },
      { port: "b", kind: "cc", channel: 0, number: 2, value: 2 },
      { kind: "cc", channel: 0, number: 3, value: 3 },
      { port: "a", kind: "cc", channel: 0, number: 4, value: 4 },
    ] as const;
    expect(recentFor(recent, "a", 2).map((e) => e.number)).toEqual([4, 3]);
    expect(recentFor(recent, "b", 5).map((e) => e.number)).toEqual([3, 2]);
  });

  it("keeps the socket's recent messages with their port", () => {
    midiIn.recent.length = 0;
    dispatchMessage({ type: "midi_in", port: "midi:KeyLab", kind: "note_on", channel: 9, number: 36, value: 100 }, { project: () => {} });
    expect(midiIn.recent.map((e) => [e.port, e.number])).toEqual([["midi:KeyLab", 36]]);
  });
});

describe("Controllers panel", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("shows a controller's script, picker, knobs, page and faders", () => {
    midiIn.recent.length = 0;
    const html = renderToStaticMarkup(<ControllerCard c={detected} scripts={scripts} port={{ id: "midi:KeyLab", name: "KeyLab 49", connected: true }} onAssign={() => {}} />);
    expect(html).toContain("KeyLab 49");
    expect(html).toContain("Auto-detect: Arturia KeyLab mkII");
    expect(html).toContain("Mackie Control");
    expect(html).toContain("None (plain MIDI)");
    expect(html).toContain("9 knobs · 9 faders · 16 pads · 3 buttons");
    expect(html).toContain("Use the DAW preset.");
    expect(html).toContain("Poly · page 2/3");
    expect(html).toContain("Cutoff");
    expect(html).toContain("width:25%");
    expect(html).toContain("Bass");
    expect(html).toContain("No messages yet.");
  });

  it("lists ports with the script each uses", () => {
    const io = { midi_inputs: [{ id: "midi:KeyLab", name: "KeyLab 49", connected: true }, { id: "midi:Other", name: "Other", connected: false }] } as IoStatus;
    const status: ControllersStatus = { scripts, focus: { track: null, device: null, page: 0, bank: 0 }, controllers: [detected] };
    const html = renderToStaticMarkup(<Ports io={io} status={status} />);
    expect(html.match(/data-testid="ctl-port"/g)).toHaveLength(2);
    expect(html).toContain("KeyLab mkII");
  });

  it("assigns scripts and focuses devices through /api/io", async () => {
    const reply: ControllersStatus = { scripts, focus: { track: 1, device: 2, page: 0, bank: 0 }, controllers: [] };
    const fetchMock = vi.fn(async (_url: string, _init?: RequestInit) => Response.json(reply));
    vi.stubGlobal("fetch", fetchMock);
    expect(await api.io.assignController("midi:KeyLab", scriptChoice(NONE))).toEqual(reply);
    await api.io.assignController("midi:KeyLab", scriptChoice(AUTO));
    await api.io.focus(1, 2);
    await api.io.controllers();
    const calls = fetchMock.mock.calls.map(([url, init]) => [url, init?.body ? JSON.parse(String(init.body)) : undefined]);
    expect(calls).toEqual([
      ["/api/io/controllers/assign", { port: "midi:KeyLab", script: null }],
      ["/api/io/controllers/assign", { port: "midi:KeyLab", script: "auto" }],
      ["/api/io/focus", { track: 1, device: 2 }],
      ["/api/io/controllers", undefined],
    ]);
  });
});
