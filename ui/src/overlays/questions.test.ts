import { describe, expect, it } from "vitest";
import { askConfirm, askText, useAsk } from "./questions";

const answer = (text: string | null) => useAsk.getState().question!.answer(text);

describe("questions", () => {
  it("resolve to the text typed, or null when cancelled, and close", async () => {
    const name = askText("Clip name", "Pattern", "Rename");
    expect(useAsk.getState().question).toMatchObject({ title: "Clip name", value: "Pattern", action: "Rename" });
    answer("Intro");
    expect(await name).toBe("Intro");
    expect(useAsk.getState().question).toBeNull();
    const cancelled = askText("Clip name", "Pattern", "Rename");
    answer(null);
    expect(await cancelled).toBeNull();
  });

  it("carries what to attempt with the text, for the sheet to run", async () => {
    const typed: string[] = [];
    const asked = askText("New folder name", "", "Create", undefined, (text) => typed.push(text));
    useAsk.getState().question!.attempt!("Mixes");
    answer("Mixes");
    expect(await asked).toBe("Mixes");
    expect(typed).toEqual(["Mixes"]);
  });

  it("a yes or no is true only for yes, and a new question cancels the one before", async () => {
    const first = askConfirm("Remove the track?", "Remove");
    const second = askConfirm("Start a new project?", "New project");
    expect(await first).toBe(false);
    answer("");
    expect(await second).toBe(true);
  });
});
