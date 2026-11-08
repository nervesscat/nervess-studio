import { expect, test } from "./fixtures";

// The studio a human runs (make dev, the desktop app, the release binary) is built with its
// default features; those used to leave out MIDI and audio input, so a MIDI keyboard was never
// listed and the Input panel said the build had no hardware support.
test("the studio's default build has MIDI and audio input", async ({ studio: page, request }) => {
  const io = await (await request.get("/api/io")).json();
  expect(io.hardware, "built with the hardware feature").toBe(true);
  await page.getByRole("tab", { name: /Input/ }).click();
  await expect(page.getByText("MIDI inputs", { exact: false }).first()).toBeVisible();
  await expect(page.getByText(/Built without hardware input support/)).toHaveCount(0);
});
