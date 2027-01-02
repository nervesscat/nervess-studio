import { expect, it } from "vitest";
import type { ParamInfo } from "../api/types";
import { paramName } from "./paramName";

const p = (id: string, name: string, group: string) => ({ id, name, group, min: 0, max: 1, default: 0, unit: "percent", choices: [] }) as unknown as ParamInfo;

it("puts the group before a name that says too little without it", () => {
  const params = [p("b1", "Gain", "Band 1"), p("b2", "Gain", "Band 2"), p("r", "R", "ENV"), p("cut", "Cutoff", "Filter"), p("mix", "Mix", ""), p("q", "Q", "")];
  expect(params.map((x) => paramName(x, params))).toEqual(["Band 1 Gain", "Band 2 Gain", "ENV R", "Cutoff", "Mix", "Q"]);
});
