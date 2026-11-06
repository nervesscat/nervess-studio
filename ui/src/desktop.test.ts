import { describe, expect, it, vi } from "vitest";
import { installDesktopMenu, MENU_EVENT } from "./desktop";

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
});
