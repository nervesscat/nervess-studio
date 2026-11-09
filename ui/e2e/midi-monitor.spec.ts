import { expect, test } from "./fixtures";

test("the MIDI monitor: empty without a device, pause freezes, kinds filter, hex and clear", async ({ studio: page }) => {
  await page.getByRole("tab", { name: /MIDI monitor/ }).click();
  const panel = page.getByTestId("midi-monitor");
  await expect(panel).toBeVisible();

  // A headless studio has no MIDI input: the panel says how to connect one.
  await expect(panel.locator(".mmon-empty")).toContainText("No MIDI input connected");

  // Pause shows as pressed and reads Resume; Resume brings the button back.
  await panel.getByRole("button", { name: "Pause" }).click();
  await expect(panel.getByRole("button", { name: "Resume" })).toHaveAttribute("aria-pressed", "true");
  await panel.getByRole("button", { name: "Resume" }).click();
  await expect(panel.getByRole("button", { name: "Pause" })).toHaveAttribute("aria-pressed", "false");

  // A click hides the Notes kind; Alt-click shows only CC; Alt-clicking CC again shows every kind.
  const notes = panel.getByRole("button", { name: "Notes", exact: true });
  const cc = panel.getByRole("button", { name: "CC", exact: true });
  await notes.click();
  await expect(notes).toHaveAttribute("aria-pressed", "false");
  await cc.click({ modifiers: ["Alt"] });
  await expect(cc).toHaveAttribute("aria-pressed", "true");
  await expect(notes).toHaveAttribute("aria-pressed", "false");
  await cc.click({ modifiers: ["Alt"] });
  await expect(notes).toHaveAttribute("aria-pressed", "true");
  await expect(cc).toHaveAttribute("aria-pressed", "true");

  // The data column follows Decoded or Hex.
  await expect(panel.locator(".mmon-head")).toContainText("Data");
  await panel.getByRole("radio", { name: "Hex" }).click();
  await expect(panel.locator(".mmon-head")).toContainText("Bytes");
  await panel.getByRole("radio", { name: "Decoded" }).click();
  await expect(panel.locator(".mmon-head")).toContainText("Data");

  // Clear leaves the list empty (still showing how to connect a device).
  await panel.getByRole("button", { name: "Clear" }).click();
  await expect(panel.locator(".mmon-empty")).toContainText("No MIDI input connected");
});
