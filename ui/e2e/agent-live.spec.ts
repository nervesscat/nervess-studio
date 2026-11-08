import { expect, expectProject, shot, test } from "./fixtures";
import type { APIRequestContext } from "@playwright/test";

/** An MCP client over HTTP, as an agent drives the studio the human has open. */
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
    return res;
  };
}

test("an agent's edits over MCP show live, and the human's Ctrl+Z undoes them step by step", async ({ studio: page, request }, testInfo) => {
  const agent = await mcpAgent(request, "live-agent");
  const headers = page.locator('[data-testid="track-header"]');
  await expect(headers).toHaveCount(0);

  // A track with an instrument and notes, then an effect: each appears without a reload.
  await agent("create_track", { name: "Bass", instrument: "synth.mono", notes: "C2:1 G1:1 A#1:2" });
  await expect(headers).toHaveCount(1);
  await expect(headers.first()).toContainText("Bass");
  await agent("add_effect", { track: "Bass", effect: "fx.drive" });
  await agent("mix", { tracks: [{ track: "Bass", volume_db: -4 }] });
  let p = await expectProject(request, (p) => p.tracks[0].bus.effects.length === 1 && p.tracks[0].bus.volume_db === -4, "drive on Bass at -4 dB");
  expect(p.clips.filter((c) => c.track === p.tracks[0].id)).toHaveLength(1);

  await page.getByRole("tab", { name: /Device rack/ }).click();
  await headers.first().click({ position: { x: 30, y: 10 } });
  await expect(page.locator(".rack .rack-card-name", { hasText: /^Drive$/ })).toBeVisible();

  // The human undoes from the keyboard: the agent's steps, one at a time, newest first.
  // Every command is logged under the agent's own name (create_track is one step of four).
  // (Only what happened since this test's project was loaded: the log outlives projects.)
  type Logged = { actor?: { name?: string }; action?: string; what?: string; command?: { type: string } };
  const actions = (await (await request.get("/api/actions?limit=50")).json()) as Logged[];
  const since = actions.slice(actions.map((a) => a.what).lastIndexOf("project_loaded") + 1);
  const logged = since.filter((a) => a.action === "command").map((a) => [a.actor?.name, a.command?.type]);
  expect(logged).toEqual(
    ["add_track", "set_instrument", "add_midi_clip", "add_notes", "add_effect", "set_track_volume"].map((t) => ["live-agent", t]),
  );
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+z");
  p = await expectProject(request, (p) => p.tracks[0].bus.volume_db === 0, "Ctrl+Z: the volume goes back");
  expect(p.tracks[0].bus.effects).toHaveLength(1);
  await page.keyboard.press("Control+z");
  p = await expectProject(request, (p) => p.tracks[0].bus.effects.length === 0, "Ctrl+Z: the effect comes off");
  expect(p.tracks).toHaveLength(1);
  await expect(page.locator(".rack .rack-card-name", { hasText: /^Drive$/ })).toHaveCount(0);
  await shot(page, testInfo, "after-undoing-the-agent");
});
