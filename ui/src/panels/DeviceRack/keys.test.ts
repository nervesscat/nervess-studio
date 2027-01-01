import { describe, expect, it } from "vitest";
import type { Device, DeviceInfoWithPresets } from "../../api/types";
import type { Chain } from "./helpers";
import { bypassCommand, moveCommand, neighbour, presetStep, rackOrder } from "./keys";

const dev = (id: number, kind = "fx.x", params: Record<string, number> = {}): Device => ({ id, kind, name: kind, params, data: {}, bypass: false });
const chain = { instrument: dev(1, "synth.x"), effects: [dev(2), dev(3), dev(4)] } as unknown as Chain;

describe("rack keyboard", () => {
  it("steps through instrument then effects, clamped at the ends", () => {
    expect(rackOrder(chain).map((d) => d.id)).toEqual([1, 2, 3, 4]);
    expect(neighbour(chain, 2, 1)?.id).toBe(3);
    expect(neighbour(chain, 1, -1)?.id).toBe(1);
    expect(neighbour(chain, 4, 1)?.id).toBe(4);
    expect(neighbour(chain, null, 1)?.id).toBe(1);
    expect(neighbour(chain, 99, -1)?.id).toBe(4);
  });

  it("moves effects one place, never the instrument or past an end", () => {
    expect(moveCommand(chain, 3, -1)).toEqual({ type: "move_effect", device: 3, index: 0 });
    expect(moveCommand(chain, 2, -1)).toBeNull();
    expect(moveCommand(chain, 4, 1)).toBeNull();
    expect(moveCommand(chain, 1, 1)).toBeNull();
    expect(bypassCommand(dev(2))).toEqual({ type: "set_bypass", device: 2, bypass: true });
  });

  it("steps presets as one set_params", () => {
    const info = {
      kind: "fx.x", name: "X", role: "effect", category: "", description: "",
      params: [{ id: "mix", name: "Mix", group: "", min: 0, max: 1, default: 0.5, unit: "normal", choices: [] }],
      presets: [{ name: "Dry", tags: [], params: { mix: 0 } }, { name: "Wet", tags: [], params: { mix: 1 } }],
    } as DeviceInfoWithPresets;
    const step = presetStep(dev(2, "fx.x", { mix: 0 }), info, 1);
    expect(step?.preset).toBe("Wet");
    expect(step?.commands).toMatchObject([{ type: "set_params", device: 2 }]);
    expect(presetStep(dev(2), undefined, 1)).toBeNull();
  });
});
