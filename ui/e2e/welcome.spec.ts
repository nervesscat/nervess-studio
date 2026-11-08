// The first-run welcome: shown once per browser, a demo opens from it, and Help shows it again.
// Each test here is a fresh browser (no welcome flag), so this spec does not use the studio fixture.

import { expect, test } from "@playwright/test";

test("the welcome shows once, a demo opens from it, and Help shows it again", async ({ page, request }) => {
  expect((await request.post("/api/files/new", { data: {} })).ok()).toBe(true);
  await page.goto("/");
  const welcome = page.getByRole("dialog", { name: "Welcome" });
  await expect(welcome).toBeVisible();
  await expect(welcome.getByRole("heading", { name: "Audio output" })).toBeVisible();

  // The first demo in the list opens its song, and the welcome closes.
  await welcome.locator(".welcome-grid button").nth(1).click();
  await expect(welcome).toHaveCount(0);
  await expect
    .poll(async () => ((await (await request.get("/api/project")).json()).tracks as unknown[]).length, { message: "the demo has tracks" })
    .toBeGreaterThan(0);

  // Dismissed once: a reload does not bring it back.
  await page.reload();
  await expect(page.getByRole("button", { name: "+ Track" })).toBeVisible();
  await expect(page.getByRole("dialog", { name: "Welcome" })).toHaveCount(0);

  // Help → Show welcome screen again brings it back; its Close button hides it.
  await page.getByRole("menubar", { name: "Main menu" }).getByRole("menuitem", { name: "Help" }).click();
  await page.locator(".cm-label", { hasText: "Show welcome screen again" }).click();
  await expect(page.getByRole("dialog", { name: "Welcome" })).toBeVisible();
  await page.getByRole("dialog", { name: "Welcome" }).locator(".fd-foot").getByRole("button", { name: "Close" }).click();
  await expect(page.getByRole("dialog", { name: "Welcome" })).toHaveCount(0);
});
