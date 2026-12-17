// A status report on the open project, from TypeScript with no dependencies (Node 22+):
//
//     node --experimental-strip-types agent/examples/status.ts [--url http://127.0.0.1:7340/mcp]
//
// Prints the project summary, a render's peak and loudness, and the open agent inbox. The
// small `Studio` class is a complete MCP client for the studio's HTTP endpoint; copy it.

type Json = any;

export class Studio {
  private id = 0;
  private session: string | null = null;
  private url: string;
  private name: string;
  constructor(url: string, name = "status-example") {
    this.url = url;
    this.name = name;
  }

  async connect(): Promise<string> {
    const init = await this.request("initialize", {
      protocolVersion: "2025-06-18",
      capabilities: {},
      clientInfo: { name: this.name, version: "1.0" },
    });
    await this.post({ jsonrpc: "2.0", method: "notifications/initialized" });
    return init.instructions ?? "";
  }

  private async post(message: Json): Promise<Json | null> {
    const headers: Record<string, string> = { "content-type": "application/json" };
    if (this.session) headers["mcp-session-id"] = this.session;
    const res = await fetch(this.url, { method: "POST", headers, body: JSON.stringify(message) });
    this.session = res.headers.get("mcp-session-id") ?? this.session;
    const text = await res.text();
    return text ? JSON.parse(text) : null;
  }

  async request(method: string, params: Json = {}): Promise<Json> {
    const reply = await this.post({ jsonrpc: "2.0", id: ++this.id, method, params });
    if (reply?.error) throw new Error(`${method}: ${reply.error.message}`);
    return reply.result;
  }

  /** Calls a tool; throws with the server's message (which says what to fix) if it failed. */
  async call(tool: string, args: Json = {}): Promise<Json> {
    const r = await this.request("tools/call", { name: tool, arguments: args });
    const text = (r.content ?? []).map((c: Json) => c.text ?? "").join("");
    if (r.isError) throw new Error(`${tool}: ${text}`);
    return r.structuredContent ?? JSON.parse(text);
  }
}

async function main() {
  const i = process.argv.indexOf("--url");
  const url = i > 0 ? process.argv[i + 1] : (process.env.NERVESS_STUDIO_MCP ?? "http://127.0.0.1:7340/mcp");
  const studio = new Studio(url);
  await studio.connect();

  const summary = await studio.call("describe_project");
  console.log(typeof summary === "string" ? summary : summary.text);

  const tracks = (await studio.call("list_tracks")).tracks as Json[];
  if (tracks.length > 0) {
    const r = await studio.call("render_and_analyze", {});
    const verdict = r.clipped_samples > 0 || r.peak_db > -1 ? "needs attention" : "ok";
    console.log(
      `render: ${r.seconds.toFixed(1)} s, peak ${r.peak_db.toFixed(1)} dBFS, ` +
        `${r.loudness_lufs.toFixed(1)} LUFS, ${r.clipped_samples} clipped samples (${verdict})`,
    );
  }

  const tools = (await studio.request("tools/list")).tools.map((t: Json) => t.name);
  if (tools.includes("inbox")) {
    const open = ((await studio.call("inbox")).requests ?? []) as Json[];
    console.log(open.length ? `inbox: ${open.length} open` : "inbox: empty");
    for (const r of open) console.log(`  #${r.id} ${r.text}`);
  }
}

if (import.meta.url === `file://${process.argv[1]}`) {
  main().catch((e) => {
    console.error(e.message ?? e);
    process.exit(1);
  });
}
