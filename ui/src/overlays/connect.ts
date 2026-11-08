// What an agent needs to connect to this studio over MCP, for the "Connect an agent" sheet.
// Pure: the page's origin in, the strings to copy out.

/** The streamable-HTTP MCP endpoint of the studio serving this page. */
export const mcpUrl = (origin: string) => `${origin.replace(/\/+$/, "")}/mcp`;

/** An entry for an MCP client's JSON config (Claude Desktop, Cursor and others take this shape). */
export function clientConfig(origin: string, name = "nervess"): string {
  return JSON.stringify({ mcpServers: { [name]: { type: "http", url: mcpUrl(origin) } } }, null, 2);
}

/** Claude Code's one-liner. */
export const claudeCodeCommand = (origin: string, name = "nervess") => `claude mcp add --transport http ${name} ${mcpUrl(origin)}`;

/** MCP over stdin/stdout instead: the client starts the studio itself. */
export const STDIO_COMMAND = "nervess-studio --stdio";
