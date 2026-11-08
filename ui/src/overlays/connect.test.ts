import { describe, expect, it } from "vitest";
import { claudeCodeCommand, clientConfig, mcpUrl } from "./connect";

describe("connect an agent", () => {
  it("points at this studio's MCP endpoint", () => {
    expect(mcpUrl("http://127.0.0.1:7340")).toBe("http://127.0.0.1:7340/mcp");
    expect(mcpUrl("http://localhost:5173/")).toBe("http://localhost:5173/mcp");
    expect(claudeCodeCommand("http://127.0.0.1:7340")).toBe("claude mcp add --transport http nervess http://127.0.0.1:7340/mcp");
    expect(JSON.parse(clientConfig("http://127.0.0.1:7340"))).toEqual({ mcpServers: { nervess: { type: "http", url: "http://127.0.0.1:7340/mcp" } } });
  });
});
