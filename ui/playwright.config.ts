// End-to-end tests: the built UI (ui/dist) served by a real studio process, driven in Chromium.
// `pnpm build` first; the studio binary is STUDIO_BIN, else ../target/debug/nervess-studio, else
// `cargo run`. Every run gets a fresh data dir, so projects and recents never leak between runs.

import { defineConfig, devices } from "@playwright/test";
import { existsSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const port = Number(process.env.E2E_PORT ?? 7351);
const ui = resolve(import.meta.dirname, "dist");
// The config is loaded again in each worker: only the main process makes the data dir.
const data = (process.env.E2E_DATA ??= mkdtempSync(join(tmpdir(), "nervess-e2e-")));
const built = resolve(import.meta.dirname, "../target/debug/nervess-studio");
const bin = process.env.STUDIO_BIN ?? (existsSync(built) ? built : null);
const args = `--port ${port} --data "${data}" --ui "${ui}"`;

export default defineConfig({
  testDir: "e2e",
  // The tests share one studio (one project at a time), so they run one after another.
  workers: 1,
  fullyParallel: false,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  timeout: 30_000,
  expect: { timeout: 5_000 },
  reporter: process.env.CI ? [["list"], ["html", { open: "never" }]] : "list",
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    viewport: { width: 1600, height: 1000 },
    screenshot: "only-on-failure",
    trace: "retain-on-failure",
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"], viewport: { width: 1600, height: 1000 } } }],
  webServer: {
    command: bin ? `"${bin}" ${args}` : `cargo run -p studio-server -- ${args}`,
    cwd: resolve(import.meta.dirname, ".."),
    url: `http://127.0.0.1:${port}/api/project`,
    reuseExistingServer: false,
    timeout: 180_000,
    stdout: "pipe",
    stderr: "pipe",
  },
});
