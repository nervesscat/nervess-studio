import { expect, test } from "./fixtures";

// The Devices / Chains / Templates switch borrowed the device-face caption: "Preset type" was
// drawn under it, doubling the toolbar's height for a label nobody needs to read.
test("the presets toolbar names its tabs for screen readers without a caption", async ({ studio: page }) => {
  await page.getByRole("tab", { name: /Presets/ }).click();
  const tabs = page.getByRole("radiogroup", { name: "Preset type" });
  await expect(tabs.getByRole("radio", { name: "Devices" })).toBeVisible();
  await expect(page.locator(".w-param-label", { hasText: "Preset type" })).toHaveCount(0);
});

test("a device is saved as a preset from its own menu, and its list has it at once", async ({ studio: page, request }) => {
  await request.post("/api/presets/delete", { data: { kind: "synth.poly", name: "Menu pad" } });
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Lead", kind: "instrument" }] } });
  const track = (await r.json()).outcomes[0].created[0] as number;
  await request.post("/api/commands", { data: { commands: [{ type: "set_instrument", track, kind: "synth.poly" }] } });
  await page.locator(`[data-testid="track-header"][data-track-id="${track}"]`).click({ position: { x: 30, y: 10 } });
  await page.getByRole("tab", { name: /Device rack/ }).click();
  const card = page.locator(".rack-card").first();
  await card.locator(".rack-card-body").getByRole("slider").nth(3).press("ArrowUp");
  const list = card.getByLabel(/preset$/);
  await expect(list).toHaveValue("");

  await card.locator(".rack-card-head").click({ button: "right", position: { x: 90, y: 8 } });
  await page.getByText("Save as preset…").click();
  const form = page.getByRole("dialog", { name: /as preset$/ });
  await form.getByLabel("Name", { exact: true }).fill("Menu pad");
  await form.getByLabel("Name", { exact: true }).press("Enter");
  await expect(form).toHaveCount(0);
  await expect(list).toHaveValue("Menu pad");

  // It loads from there too.
  await list.selectOption({ index: 0 });
  await expect(list).toHaveValue("");
  await list.selectOption("Menu pad");
  await expect(list).toHaveValue("Menu pad");
  await request.post("/api/presets/delete", { data: { kind: "synth.poly", name: "Menu pad" } });
});
