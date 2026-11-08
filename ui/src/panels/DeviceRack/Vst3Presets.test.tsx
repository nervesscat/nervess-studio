import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { Vst3Preset } from "../../api/types";
import { Vst3PresetView } from "./Vst3Presets";

const preset = (over: Partial<Vst3Preset> = {}): Vst3Preset => ({
  name: "Warm Pad",
  path: "/presets/Vendor/Plugin/Warm Pad.vstpreset",
  folder: "",
  ...over,
});

const view = (presets: Vst3Preset[], error: string | null = null, busy = false, saveName = "") =>
  renderToStaticMarkup(
    <Vst3PresetView
      presets={presets}
      value=""
      busy={busy}
      error={error}
      saveName={saveName}
      onSaveName={() => {}}
      onPick={() => {}}
      onSave={() => {}}
    />,
  );

describe("VST3 preset picker", () => {
  it("offers only saving for a plugin with no presets installed", () => {
    const html = view([]);
    expect(html).not.toContain("VST3 preset</span>");
    expect(html).toContain('placeholder="Save as…"');
  });

  it("saves under the name typed, and not without one", () => {
    expect(view([], null, false, "Mine")).not.toContain("disabled");
    expect(view([], null, false, "  ")).toContain("disabled");
  });

  it("lists the presets, a bank's folder before its name", () => {
    const html = view([preset(), preset({ name: "Pluck", path: "/p/Bass/Pluck.vstpreset", folder: "Bass" })]);
    expect(html).toContain("VST3 preset");
    expect(html).toContain(">Warm Pad</option>");
    expect(html).toContain(">Bass / Pluck</option>");
  });

  it("says why a load or save failed, and is inert while one runs", () => {
    expect(view([preset()], "a preset for another plugin")).toContain("a preset for another plugin");
    expect(view([preset()], null, true)).toContain("disabled");
  });
});
