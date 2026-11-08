import { describe, expect, it, vi } from "vitest";
import { installDesktopMenu, MENU_ACTIONS, MENU_EVENT } from "./desktop";

describe("desktop menu events", () => {
  it("run the shortcut with the named label", () => {
    const mixer = vi.fn();
    const target = new EventTarget();
    const uninstall = installDesktopMenu(() => [{ keys: "F9", label: "Mixer", run: mixer }], target);
    target.dispatchEvent(new CustomEvent(MENU_EVENT, { detail: "Mixer" }));
    target.dispatchEvent(new CustomEvent(MENU_EVENT, { detail: "Nothing" }));
    expect(mixer).toHaveBeenCalledTimes(1);
    uninstall();
    target.dispatchEvent(new CustomEvent(MENU_EVENT, { detail: "Mixer" }));
    expect(mixer).toHaveBeenCalledTimes(1);
  });

  it("prefer the latest registration, and know the key-less menu actions", () => {
    const outer = vi.fn();
    const inner = vi.fn();
    const target = new EventTarget();
    const uninstall = installDesktopMenu(
      () => [
        { label: "Zoom in", run: outer },
        { label: "Zoom in", run: inner },
      ],
      target,
    );
    target.dispatchEvent(new CustomEvent(MENU_EVENT, { detail: "Zoom in" }));
    expect(inner).toHaveBeenCalledTimes(1);
    expect(outer).not.toHaveBeenCalled();
    uninstall();
    expect(MENU_ACTIONS.map((a) => a.label)).toContain("Add track: Instrument");
  });
});
