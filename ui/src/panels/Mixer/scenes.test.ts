import { describe, expect, it } from "vitest";
import type { MixerScene } from "../../api/types";
import { sceneKeys } from "./Scenes";

const scene = (id: number, name: string) => ({ id, name, master_db: 0, strips: [] }) as MixerScene;

describe("scene keys", () => {
  it("binds Shift+1..9 to the first nine scenes", () => {
    const keys = sceneKeys(Array.from({ length: 11 }, (_, i) => scene(100 + i, `S${i}`)));
    expect(keys).toHaveLength(9);
    expect(keys[0]).toEqual({ keys: "Shift+1", label: "Recall mixer scene 1 (S0)", command: { type: "recall_mixer_scene", scene: 100 } });
    expect(keys[8].keys).toBe("Shift+9");
    expect(sceneKeys([])).toEqual([]);
  });
});
