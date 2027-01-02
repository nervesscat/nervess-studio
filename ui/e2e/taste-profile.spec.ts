import { expect, test } from "./fixtures";

test("profile panel: the human pins a fact, sees why, and forgets one", async ({ studio: page, request }) => {
  // Something to learn from: a tempo and a track the human made.
  const r = await request.post("/api/commands", {
    data: { commands: [{ type: "set_tempo", bpm: 117 }, { type: "add_track", name: "Bass", kind: "instrument", color: null, index: null }] },
  });
  expect(r.ok()).toBe(true);

  await page.getByRole("tab", { name: /Taste profile/ }).click();
  const panel = page.getByLabel("Taste profile: what agents learnt");
  const tempo = panel.locator(".tst-fact").filter({ has: page.getByRole("button", { name: "Tempo", exact: true }) });
  await expect(tempo).toContainText("bpm");

  // Pin a tempo of the human's own: it holds whatever the log says, and agents read it.
  await tempo.hover();
  await tempo.getByRole("button", { name: "Pin" }).click();
  await panel.getByRole("textbox", { name: "Value for Tempo" }).fill("140");
  await panel.getByRole("textbox", { name: "Why (optional)" }).fill("club tempo");
  await panel.getByRole("textbox", { name: "Why (optional)" }).press("Enter");
  await expect(tempo).toContainText('140 (pinned: "club tempo")');
  const brief = await (await request.get("/api/taste?edits=0")).json();
  expect(brief.corrections.pins.some((p: { key: string; value: number }) => p.key === "tempo" && p.value === 140)).toBe(true);

  // Why: what was learnt under the pin.
  await tempo.getByRole("button", { name: "Tempo", exact: true }).click();
  await expect(panel.getByRole("list", { name: "Why Tempo" })).toContainText("Learnt:");

  // Unpin, then forget it: it moves to Forgotten, and Restore brings it back.
  await tempo.hover();
  await tempo.getByRole("button", { name: "Unpin" }).click();
  await expect(tempo).not.toContainText("pinned");
  await tempo.hover();
  await tempo.getByRole("button", { name: "Forget" }).click();
  const forgotten = panel.getByRole("region", { name: "Forgotten" });
  await expect(forgotten).toContainText("Tempo");
  await forgotten.getByRole("button", { name: "Restore" }).click();
  await expect(forgotten).toHaveCount(0);
  await expect(tempo).toContainText("bpm");

  // Opened again, it shows what it read before while the studio reads the log anew.
  await page.route("**/api/taste?**", () => {});
  await page.getByRole("tab", { name: /Mixer/ }).click();
  await page.getByRole("tab", { name: /Taste profile/ }).click();
  await expect(tempo).toContainText("bpm");
  await panel.getByRole("combobox").first().selectOption("project");
  await expect(panel).toContainText("Reading the log…");
});
