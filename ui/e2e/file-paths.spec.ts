import { expect, test } from "./fixtures";
import type { Locator } from "@playwright/test";

/** Where the path's first and last characters are drawn, left to right. */
async function ends(path: Locator) {
  return path.evaluate((e) => {
    const text = e.firstChild as Text;
    const at = (i: number) => {
      const r = document.createRange();
      r.setStart(text, i);
      r.setEnd(text, i + 1);
      return r.getBoundingClientRect().left;
    };
    const s = text.data;
    return { first: at(0), last: at(s.length - 1), text: s };
  });
}

// The file lists ellipsize long paths from the left with `direction: rtl`, which also moved the
// leading "/" of an absolute path to the far right: "…/projects/song.wav/".
test("an exported file's path reads left to right, with no slash after the name", async ({ studio: page }) => {
  await page.keyboard.press("Control+Shift+E");
  const dialog = page.getByRole("dialog");
  await dialog.locator(".ex-path").fill("paths-check.wav");
  await dialog.getByRole("button", { name: "Export" }).click();
  const path = dialog.locator(".ex-file .fd-path").first();
  await expect(path).toContainText("paths-check.wav");
  const { first, last, text } = await ends(path);
  expect(text.startsWith("/")).toBe(true);
  expect(first, `"/" is drawn before the name in ${text}`).toBeLessThan(last);
});

test("a recent project's path reads left to right in the Open dialog", async ({ studio: page, request }) => {
  expect((await request.post("/api/files/save-as", { data: { path: "paths-check" } })).ok()).toBe(true);
  await page.keyboard.press("Control+O");
  const path = page.getByRole("dialog").locator(".fd-item .fd-path", { hasText: "paths-check.nervess" }).first();
  await expect(path).toBeVisible();
  const { first, last, text } = await ends(path);
  expect(first, `"/" is drawn before the name in ${text}`).toBeLessThan(last);
});
