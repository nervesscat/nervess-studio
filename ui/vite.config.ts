import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

// The studio process (cargo run -p studio-server) serves the API on 7340; STUDIO_URL overrides.
const studio = process.env.STUDIO_URL ?? "http://127.0.0.1:7340";

export default defineConfig({
  plugins: [react()],
  server: {
    proxy: {
      "/api": studio,
      "/mcp": studio,
      "/ws": { target: studio.replace(/^http/, "ws"), ws: true },
    },
  },
  // Unit tests only: e2e/ is Playwright's (pnpm e2e).
  test: { environment: "node", include: ["src/**/*.test.{ts,tsx}"] },
});
