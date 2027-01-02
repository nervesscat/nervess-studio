import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { Project, RunningPlugin } from "../../api/types";
import { crashNotice, PluginCrashNotice, SandboxSwitchView, runningOf } from "./PluginCrash";

const plugin = (over: Partial<RunningPlugin> = {}): RunningPlugin => ({
  device: 7,
  kind: "vst3:0123456789ABCDEF0123456789ABCDEF",
  latency: 0,
  has_editor: false,
  editor_open: false,
  sandboxed: true,
  pid: 1234,
  crashed: false,
  hung: false,
  ...over,
});

const render = (p: RunningPlugin | undefined, reloading = false, error: string | null = null) =>
  renderToStaticMarkup(<PluginCrashNotice plugin={p} reloading={reloading} error={error} onReload={() => {}} />);

describe("plugin crash strip", () => {
  it("finds a device's instance", () => {
    expect(runningOf([plugin(), plugin({ device: 9 })], 9)?.device).toBe(9);
    expect(runningOf([plugin()], 3)).toBeUndefined();
  });

  it("shows nothing for a healthy or unknown plugin", () => {
    expect(render(plugin())).toBe("");
    expect(render(undefined)).toBe("");
  });

  it("says the plugin crashed or hung and offers a reload", () => {
    const html = render(plugin({ crashed: true }));
    expect(html).toContain('role="alert"');
    expect(html).toContain(">Plugin crashed<");
    expect(html).toContain(">Reload</button>");
    expect(render(plugin({ crashed: true, hung: true }))).toContain(">Plugin stopped responding<");
    const busy = render(plugin({ crashed: true }), true, "the plugin host did not answer");
    expect(busy).toContain("disabled");
    expect(busy).toContain("Reloading…");
    expect(busy).toContain("the plugin host did not answer");
  });
});

describe("sandbox switch", () => {
  const view = (over: Partial<Parameters<typeof SandboxSwitchView>[0]> = {}) =>
    renderToStaticMarkup(
      <SandboxSwitchView on={false} locked={false} hostFound busy={false} error={null} onChange={() => {}} {...over} />,
    );

  it("shows the choice and lets the user change it", () => {
    const html = view();
    expect(html).toContain('type="checkbox"');
    expect(html).not.toContain("checked");
    expect(html).not.toContain("disabled");
    expect(view({ on: true })).toContain("checked");
  });

  it("is locked when every plugin is sandboxed, and off when no host is installed", () => {
    expect(view({ on: true, locked: true })).toContain("disabled");
    expect(view({ hostFound: false })).toContain("disabled");
  });

  it("says why an error happened", () => {
    expect(view({ error: "not a plugin kind" })).toContain("not a plugin kind");
  });
});

describe("a crash told anywhere in the window", () => {
  const dev = (id: number, name: string) => ({ id, name, kind: "clap:x", bypass: false, params: {} });
  const project = {
    tracks: [{ name: "Bass", instrument: dev(7, "Vital"), bus: { effects: [dev(8, "Big Verb")] } }],
    master: { effects: [dev(9, "Glue")] },
  } as unknown as Project;
  it("names the plugin, the track and what it does to the sound", () => {
    expect(crashNotice(project, plugin({ device: 7, crashed: true }))).toBe("Vital crashed. Bass is silent until it is loaded again.");
    expect(crashNotice(project, plugin({ device: 8, crashed: true, hung: true }))).toBe("Big Verb stopped responding. Bass plays without it until it is loaded again.");
    expect(crashNotice(project, plugin({ device: 9, crashed: true }))).toBe("Glue crashed. The master plays without it until it is loaded again.");
    expect(crashNotice(project, plugin({ device: 99, crashed: true }))).toBeNull();
  });
});
