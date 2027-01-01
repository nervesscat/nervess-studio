import { expect, test } from "./fixtures";

test("taste view: agent edits you undo show as undone, feedback is logged", async ({ studio: page, request }) => {
  // An agent over MCP adds a track and an effect; the human undoes the effect.
  const init = await request.post("/mcp", {
    data: { jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-03-26", capabilities: {}, clientInfo: { name: "e2e-agent", version: "1" } } },
  });
  const sid = init.headers()["mcp-session-id"];
  const agent = async (commands: unknown[]) => {
    const r = await request.post("/mcp", {
      headers: sid ? { "mcp-session-id": sid } : {},
      data: { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "execute", arguments: { commands } } },
    });
    expect(r.ok()).toBe(true);
    return JSON.parse((await r.json()).result.content[0].text) as { outcomes: { created: number[] }[] };
  };
  const track = (await agent([{ type: "add_track", name: "Pad", kind: "instrument" }])).outcomes[0].created[0];
  await agent([{ type: "add_effect", track, kind: "fx.delay" }]);
  expect((await request.post("/api/undo")).ok()).toBe(true);

  await page.getByRole("tab", { name: "Taste", exact: true }).click();
  const taste = page.getByLabel("Taste");
  await expect(taste.getByText("e2e-agent").first()).toBeVisible();
  // The studio (and its action log) is shared by every spec: look at this agent's newest edits.
  const edits = taste.getByRole("list", { name: "Recent agent edits" }).locator('li[title*="by e2e-agent"]');
  await expect(edits.filter({ hasText: "Added Delay" }).first()).toContainText("undone");
  await expect(edits.filter({ hasText: "Added instrument track “Pad”" }).first()).toContainText("kept");

  // Feedback in the human's words reaches the log as a taste event.
  await taste.getByRole("button", { name: "−" }).click();
  const box = taste.getByRole("textbox", { name: "Feedback for agents" });
  await box.fill("No delay on pads");
  await box.press("Enter");
  await expect(taste.getByText("No delay on pads").first()).toBeVisible();
  const actions = await (await request.get("/api/actions?limit=20")).json();
  expect(actions.some((a: { what?: string; detail?: { text?: string; sentiment?: string } }) => a.what === "feedback" && a.detail?.text === "No delay on pads" && a.detail.sentiment === "dislike")).toBe(true);

  // The choice of view sticks across reloads.
  await page.reload();
  await expect(page.getByRole("tab", { name: "Taste", exact: true })).toHaveAttribute("aria-selected", "true");
});
