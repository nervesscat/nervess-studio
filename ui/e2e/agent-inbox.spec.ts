import { expect, test } from "./fixtures";
import type { APIRequestContext } from "@playwright/test";

/** An MCP client over HTTP, as an agent answers the human's requests. */
async function mcpAgent(request: APIRequestContext, name: string) {
  const init = await request.post("/mcp", {
    data: { jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name, version: "1" } } },
  });
  expect(init.ok()).toBe(true);
  const sid = init.headers()["mcp-session-id"];
  let id = 1;
  return async (tool: string, args: Record<string, unknown>) => {
    const r = await request.post("/mcp", {
      headers: { "mcp-session-id": sid },
      data: { jsonrpc: "2.0", id: ++id, method: "tools/call", params: { name: tool, arguments: args } },
    });
    expect(r.ok()).toBe(true);
    const res = (await r.json()).result;
    expect(res.isError ?? false, res.content?.[0]?.text).toBe(false);
    return JSON.parse(res.content[0].text);
  };
}

test("the human posts a request, an agent answers it over MCP, and the reply shows in the inbox", async ({ studio: page, request }) => {
  const inbox = page.locator(".inbox");
  const rows = page.locator(".inbox-row");
  await expect(page.locator(".inbox-count")).toHaveText("0 open");

  // The human asks from the inbox's text box; it shows as an open request.
  await page.getByLabel("Ask an agent").fill("Make the bass darker");
  // Escape leaves the field, and the words stay until they are sent.
  await page.getByLabel("Ask an agent").press("Escape");
  await expect(page.getByLabel("Ask an agent")).toHaveValue("Make the bass darker");
  await page.getByLabel("Ask an agent").press("Enter");
  await expect(rows).toHaveCount(1);
  await expect(rows.first()).toContainText("Make the bass darker");
  await expect(rows.first()).not.toHaveClass(/is-done/);
  await expect(page.locator(".inbox-count")).toHaveText("1 open");

  // An agent reads the open requests over MCP and marks one done with its reply.
  const agent = await mcpAgent(request, "inbox-agent");
  const open = (await agent("inbox", {})) as { id: number; text: string }[];
  const req = open.find((r) => r.text === "Make the bass darker");
  expect(req, "the request is open for agents").toBeTruthy();
  await agent("inbox_done", { id: req!.id, reply: "Rolled the top off the bass." });

  // The row turns done, shows the reply, and the count drops back to zero.
  await expect(rows.first()).toHaveClass(/is-done/);
  await expect(rows.first().locator(".inbox-reply")).toContainText("Rolled the top off the bass.");
  await expect(page.locator(".inbox-count")).toHaveText("0 open");

  // Folding the inbox keeps it folded across a reload (per browser), and unfolds again.
  await page.locator(".inbox-title").click();
  await expect(inbox).toHaveClass(/is-closed/);
  await page.reload();
  await expect(page.locator(".inbox")).toHaveClass(/is-closed/);
  await page.locator(".inbox-title").click();
  await expect(page.locator(".inbox")).not.toHaveClass(/is-closed/);
  await expect(rows.first()).toContainText("Make the bass darker");
});

test("a request sent by mistake is taken back, and its words return to the box", async ({ studio: page, request }) => {
  const box = page.getByLabel("Ask an agent", { exact: true });
  await box.fill("make the bas darker");
  await box.press("Enter");
  const row = page.locator(".inbox-row", { hasText: "make the bas darker" });
  await expect(row).toBeVisible();
  await row.getByRole("button", { name: /Take back/ }).click();
  await expect(row).toHaveCount(0);
  await expect(box).toHaveValue("make the bas darker");
  await expect(box).toBeFocused();
  const left = (await (await request.get("/api/inbox")).json()) as { text: string }[];
  expect(left.map((r) => r.text)).not.toContain("make the bas darker");
});
