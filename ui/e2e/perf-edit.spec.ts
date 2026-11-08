// An edit re-renders what it changed, not the whole studio. Every edit (from the UI, an agent or
// undo) arrives as a whole new project over the socket; the store shares the unchanged parts
// with the previous one (lib/share.ts), and the strips, track rows, device cards and preset rows
// are memoized on them. This counts the components React really renders for one volume change
// on a 6-track demo, through a stand-in for the React DevTools hook (as the DevTools count it).

import { resolve } from "node:path";
import { expect, test } from "./fixtures";

const DEMO = resolve(import.meta.dirname, "../../demos/funk-night-shift-boogie/funk-night-shift-boogie.nervess");

test("a volume change re-renders a handful of components, not every panel", async ({ page, request }, testInfo) => {
  await page.addInitScript(() => {
    const w = window as unknown as { __renders: Record<string, number>; __count: boolean };
    w.__renders = {};
    type Fiber = { type: unknown; alternate: Fiber | null; child: Fiber | null; sibling: Fiber | null; flags: number };
    const walk = (root: Fiber) => {
      const stack = [root];
      while (stack.length) {
        const f = stack.pop()!;
        // A function component that did work in this commit (React's PerformedWork flag).
        if (typeof f.type === "function" && (!f.alternate || f.flags & 1)) {
          const t = f.type as { displayName?: string; name?: string };
          const k = t.displayName || t.name || "?";
          w.__renders[k] = (w.__renders[k] ?? 0) + 1;
        }
        // Only into subtrees this commit touched.
        if (!f.alternate || f.child !== f.alternate.child) for (let c = f.child; c; c = c.sibling) stack.push(c);
      }
    };
    (window as unknown as { __REACT_DEVTOOLS_GLOBAL_HOOK__: unknown }).__REACT_DEVTOOLS_GLOBAL_HOOK__ = {
      supportsFiber: true,
      inject: () => 1,
      onCommitFiberRoot: (_: unknown, root: { current: Fiber }) => w.__count && walk(root.current),
      onCommitFiberUnmount: () => {},
      onPostCommitFiberRoot: () => {},
      checkDCE: () => {},
    };
  });
  expect((await request.post("/api/files/open", { data: { path: DEMO } })).ok()).toBe(true);
  await page.addInitScript(() => localStorage.setItem("nervess.welcome.seen", "1"));
  await page.goto("/");
  await expect(page.getByTestId("track-header")).toHaveCount(6);
  // Every editor tab mounted once (they stay mounted, hidden), so all of them could re-render.
  for (const key of ["F9", "F6", "Alt+4", "F7"]) await page.keyboard.press(key);
  await page.waitForTimeout(1500);

  const p = await (await request.get("/api/project")).json();
  const track = p.tracks[1].id;
  await page.evaluate(() => ((window as unknown as { __count: boolean }).__count = true));
  const r = await request.post("/api/commands", { data: { commands: [{ type: "set_track_volume", track, volume_db: -7.5 }] } });
  expect(r.ok()).toBe(true);
  await expect.poll(() => page.evaluate(() => Object.keys((window as unknown as { __renders: object }).__renders).length)).toBeGreaterThan(0);
  await page.waitForTimeout(500);
  const renders = await page.evaluate(() => (window as unknown as { __renders: Record<string, number> }).__renders);
  const total = Object.values(renders).reduce((a, b) => a + b, 0);
  const top = Object.entries(renders).sort((a, b) => b[1] - a[1]).slice(0, 12);
  testInfo.annotations.push({ type: "perf", description: `renders for one edit: ${total} ${JSON.stringify(top)}` });
  console.log(`perf one volume edit: ${total} component renders`, top);
  // The edited track's strip and header (and what is inside them) render; the other strips,
  // the device cards and the preset rows do not.
  // (memoLatest names them, so these hold in a minified build too.)
  expect(renders["Latest(Strip)"]).toBeGreaterThan(0);
  expect(renders["Strip"] ?? 0).toBeLessThanOrEqual(1);
  expect(renders["DeviceCard"] ?? 0).toBe(0);
  expect(total).toBeLessThan(150);
});
