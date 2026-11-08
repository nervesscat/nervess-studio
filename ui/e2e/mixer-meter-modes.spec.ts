import { addTrackFromUi, expect, shot, test } from "./fixtures";

test("the mixer's meter mode switches every strip's scale and sticks after a reload", async ({ studio: page, request }, testInfo) => {
  const track = await addTrackFromUi(page, request);
  await page.getByRole("tab", { name: /Mixer/ }).click();
  const strip = page.locator(`[data-testid="mixer-strip"][data-track-id="${track.id}"]`);
  const mode = page.getByRole("combobox", { name: "Meter mode" });
  await expect(strip).toBeVisible();
  await expect(mode.locator("option:checked")).toHaveText("Peak");
  await expect(strip.getByTestId("mixer-scale")).toHaveAttribute("data-mode", "peak");
  await expect(strip.getByTestId("mixer-scale")).toContainText("+6");

  await mode.selectOption({ label: "K-14" });
  for (const s of await page.getByTestId("mixer-strip").all()) {
    await expect(s.getByTestId("mixer-meter")).toHaveAttribute("data-mode", "k14");
    await expect(s.getByTestId("mixer-scale")).toHaveAttribute("data-mode", "k14");
  }
  // The scale reads K units: its top is +14 (full scale), and it has no +6 dB mark.
  const scale = strip.getByTestId("mixer-scale");
  await expect(scale).toContainText("+14");
  await expect(scale).not.toContainText("+6");

  await page.reload();
  await expect(page.getByRole("button", { name: "+ Track" })).toBeVisible();
  const tab = page.getByRole("tab", { name: /Mixer/ });
  if ((await tab.getAttribute("aria-selected")) !== "true") await tab.click();
  await expect(page.getByRole("combobox", { name: "Meter mode" }).locator("option:checked")).toHaveText("K-14");
  await expect(page.locator(`[data-testid="mixer-strip"][data-track-id="${track.id}"]`).getByTestId("mixer-meter")).toHaveAttribute(
    "data-mode",
    "k14",
  );
  await shot(page, testInfo, "mixer-k14");
});
