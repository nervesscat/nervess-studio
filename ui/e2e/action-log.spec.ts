// The action log panel: the human's edits and an agent's show with who made them; the filter
// narrows by words; "undo back to before this" on an older entry undoes it and everything
// after in one go; the panel's own Undo / Redo buttons work.

import { addTrackFromUi, expect, expectProject, test } from "./fixtures";

test("action log: who did what, filter, undo back to an entry, its undo/redo buttons", async ({ studio: page, request }) => {
  const a = await addTrackFromUi(page, request);
  await page.locator(`[data-testid="track-header"][data-track-id="${a.id}"]`).getByRole("button", { name: "M", exact: true }).click();
  await expectProject(request, (p) => p.tracks[0].mute, "muted");

  // An agent over MCP adds a track (a fresh name: the log outlives projects).
  const strings = `Strings ${Date.now()}`;
  const init = await request.post("/mcp", {
    data: { jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-03-26", capabilities: {}, clientInfo: { name: "log-agent", version: "1" } } },
  });
  const sid = init.headers()["mcp-session-id"];
  const r = await request.post("/mcp", {
    headers: sid ? { "mcp-session-id": sid } : {},
    data: { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "execute", arguments: { commands: [{ type: "add_track", name: strings, kind: "instrument" }] } } },
  });
  expect(r.ok()).toBe(true);
  await expectProject(request, (p) => p.tracks.length === 2, "the agent's track");

  const logList = page.getByRole("log", { name: /Actions:/ });
  const row = (text: RegExp) => logList.locator(".alog-row").filter({ hasText: text }).first();
  await expect(row(new RegExp(strings))).toBeVisible();
  await expect(row(new RegExp(strings)).locator(".alog-actor")).toHaveText("log-agent");
  await expect(row(/Mute|Muted/i).locator(".alog-actor")).toHaveText("you");

  // The filter narrows to matching entries.
  const filter = page.getByRole("searchbox", { name: "Filter actions by text or command type" });
  await filter.fill(strings);
  await expect(logList.locator(".alog-row")).toHaveCount(1);
  await filter.fill("");

  // Undo back to before the mute: the mute and the agent's track both go.
  await row(/Mute|Muted/i).hover();
  await row(/Mute|Muted/i).getByRole("button", { name: "Undo back to before this" }).click();
  const p = await expectProject(request, (p) => p.tracks.length === 1 && !p.tracks[0].mute, "back to before the mute");
  expect(p.can_redo).toBe(true);

  // The panel's Redo twice: both back; its Undo once: the agent's track goes again.
  const redo = page.locator(".alog-btn[title^='Redo']");
  const undo = page.locator(".alog-btn[title^='Undo (']");
  await redo.click();
  await expectProject(request, (p) => p.tracks[0].mute, "the mute redone");
  await redo.click();
  await expectProject(request, (p) => p.tracks.length === 2 && p.tracks[0].mute, "the agent's track redone");
  await undo.click();
  await expectProject(request, (p) => p.tracks.length === 1 && p.tracks[0].mute, "the agent's track undone");
});
