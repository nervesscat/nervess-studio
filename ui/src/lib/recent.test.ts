import { expect, it } from "vitest";
import { twinHint } from "./recent";

it("tells two recent projects of one name apart by their file, else their folder", () => {
  const all = [
    { name: "Neon", path: "/p/neon.nervess" },
    { name: "Neon", path: "/p/neon v2.nervess" },
    { name: "Neon", path: "/old/neon.nervess" },
    { name: "Rain", path: "/p/rain.nervess" },
  ];
  expect(all.map((r) => twinHint(r, all))).toEqual(["p/neon", "neon v2", "old/neon", undefined]);
});
