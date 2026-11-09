import { afterEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { api, controllersPush, dispatchMessage, midiIn } from "../../api/client";
import type { ControllersStatus, ControllerStatus, IoStatus, ProfileSummary } from "../../api/types";
import { ControllerCard, Ports, ScriptEditorView, VelocityPicker } from "./index";
import { AUTO, controlCounts, curveLabel, curveOf, curveOptions, curvePick, knobsTitle, NONE, parseScript, recentFor, SCRIPT_CURVE, scriptChoice, scriptOptions, scriptText, scriptValue } from "./model";

const keylab: ProfileSummary = {
  id: "arturia.keylab_mk2", name: "KeyLab mkII", vendor: "Arturia", protocol: "midi",
  knobs: 9, faders: 9, pads: 16, buttons: ["play", "stop", "track_next"], notes: "Use the DAW preset.",
};
const mackie: ProfileSummary = { id: "mackie.mcu", name: "Mackie Control", vendor: "Mackie", protocol: "mackie", knobs: 8, faders: 9, pads: 0, buttons: [], notes: "" };
const scripts = [keylab, mackie];

const detected: ControllerStatus = {
  port: "midi:KeyLab", script: keylab.id, assigned: false, velocity: "linear",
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

describe("Controllers velocity and scripts", () => {
  it("maps velocity picks to curves and back", () => {
    expect(curveOf(SCRIPT_CURVE)).toBeNull();
    expect(curveOf("soft")).toBe("soft");
    expect(curveOf("fixed", 300)).toEqual({ fixed: 127 });
    expect(curveOf("fixed", 0)).toEqual({ fixed: 1 });
    expect(curveOf("fixed")).toEqual({ fixed: 100 });
    expect(curvePick({ fixed: 90 })).toBe("fixed");
    expect(curvePick("hard")).toBe("hard");
    expect(curveLabel({ fixed: 90 })).toBe("Fixed 90");
    expect(curveOptions("soft").map((o) => o.label)).toEqual(["Script default (Soft)", "Linear", "Soft", "Hard", "Fixed"]);
  });

  it("checks the editor's JSON before saving", () => {
    const script = { id: "user.keylab", name: "My KeyLab", protocol: "midi" as const, knobs: { cc: [74, 71], mode: "relative_twos" as const }, velocity: { fixed: 100 } };
    expect(parseScript(scriptText(script))).toEqual({ script });
    expect(parseScript("{ nope")).toHaveProperty("error");
    expect(parseScript("[]")).toEqual({ error: "A script is a JSON object." });
    expect(parseScript('{"id":"x"}')).toEqual({ error: "The script needs a name." });
    expect(parseScript('{"id":" ","name":"x"}')).toEqual({ error: "The script needs an id." });
  });

  it("shows the curve picker with its fixed velocity, and the editor with the studio's error", () => {
    const own = renderToStaticMarkup(<VelocityPicker curve={{ fixed: 90 }} own onChange={() => {}} />);
    expect(own).toContain("Script default (Fixed 90)");
    expect(own).toContain('aria-label="Fixed velocity"');
    expect(own).toContain('value="90"');
    const followsScript = renderToStaticMarkup(<VelocityPicker curve="soft" own={false} onChange={() => {}} />);
    expect(followsScript).not.toContain("Fixed velocity");
    const card = renderToStaticMarkup(<ControllerCard c={detected} scripts={scripts} onAssign={() => {}} />);
    expect(card).toContain("Script default (Linear)");
    expect(card).toContain("Edit script");
    const editor = renderToStaticMarkup(<ScriptEditorView text={'{"id":"x"}'} error="unknown field `knob`" saving={false} onChange={() => {}} onSave={() => {}} onCancel={() => {}} />);
    expect(editor).toContain("{&quot;id&quot;:&quot;x&quot;}");
    expect(editor).toContain("unknown field `knob`");
    expect(editor).toContain("Save script");
  });

  it("keeps the socket's controller status and calls the new routes", async () => {
    const status: ControllersStatus = { scripts, focus: { track: null, device: null, page: 0, bank: 0 }, controllers: [detected] };
    const got: ControllersStatus[] = [];
    dispatchMessage({ type: "controllers", ...status }, { project: () => {}, controllers: (s) => got.push(s) });
    expect(controllersPush.latest).toEqual(status);
    expect(controllersPush.at).toBeGreaterThan(0);
    expect(got).toEqual([status]);

    const fetchMock = vi.fn(async (url: string, _init?: RequestInit) =>
      url === "/api/io/controllers/scripts" ? Response.json({ error: "script id must not be empty" }, { status: 400 }) : Response.json(status),
    );
    vi.stubGlobal("fetch", fetchMock);
    await api.io.setVelocity("midi:KeyLab", { fixed: 100 });
    await api.io.setVelocity("midi:KeyLab", null);
    await api.io.script("user/odd id");
    await expect(api.io.saveScript({ id: "", name: "x" })).rejects.toThrow("script id must not be empty");
    const calls = fetchMock.mock.calls.map(([url, init]) => [url, init?.body ? JSON.parse(String(init.body)) : undefined]);
    expect(calls).toEqual([
      ["/api/io/controllers/velocity", { port: "midi:KeyLab", curve: { fixed: 100 } }],
      ["/api/io/controllers/velocity", { port: "midi:KeyLab", curve: null }],
      ["/api/io/controllers/scripts/user%2Fodd%20id", undefined],
      ["/api/io/controllers/scripts", { script: { id: "", name: "x" } }],
    ]);
    vi.unstubAllGlobals();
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
