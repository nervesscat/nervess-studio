# Agents (MCP)

The studio is an MCP server: an agent can read the project, create tracks, write notes, set
parameters, mix, render and analyse the result, and read the action log. This page is about
connecting one. The tools themselves are in the [MCP tool reference](mcp/README.md); how an
agent should work is in the [agent guide](../agents/README.md).

## Two ways to connect

| Transport | Address | Use it when |
| --- | --- | --- |
| HTTP | `http://127.0.0.1:7340/mcp` | The studio is running and you want to work alongside the agent in the UI. **Recommended.** |
| stdio | `nervess-studio --stdio` | The client starts its own studio process, with no UI. |

**HTTP** shares the running studio: the agent edits the project you have open, and you see
every change live. It is MCP over streamable HTTP with plain JSON replies: `POST /mcp` (GET is
not supported); the `initialize` reply carries an `mcp-session-id` header that later requests
send back. The studio listens on 127.0.0.1 only.

**stdio** starts a separate studio in that process: one JSON-RPC message per line on
stdin/stdout, until stdin closes. It opens the data dir (`--data`) and the project given with
`--project` (else an empty one), and writes to the same action log, but it does not serve the
UI, is not the project a running studio has open, and does not autosave. Nothing it does is
saved to a project file unless you load the result yourself, so prefer HTTP for real work.

To have a `nervess-studio` binary on your `PATH` for stdio:

```sh
cargo install --path crates/studio-server   # installs ~/.cargo/bin/nervess-studio
```

## Claude Code

With the studio running:

```sh
claude mcp add --transport http nervess-studio http://127.0.0.1:7340/mcp
```

or in a project's `.mcp.json`:

```json
{
  "mcpServers": {
    "nervess-studio": {
      "type": "http",
      "url": "http://127.0.0.1:7340/mcp"
    }
  }
}
```

stdio instead (the client starts the studio):

```json
{
  "mcpServers": {
    "nervess-studio": {
      "command": "nervess-studio",
      "args": ["--stdio"]
    }
  }
}
```

## Claude Desktop

Claude Desktop starts local servers over stdio, configured in `claude_desktop_config.json`
(Settings → Developer → Edit Config). Use the full path to the binary:

```json
{
  "mcpServers": {
    "nervess-studio": {
      "command": "/home/you/.cargo/bin/nervess-studio",
      "args": ["--stdio", "--project", "/home/you/.local/share/nervess-studio/projects/song.nervess"]
    }
  }
}
```

`--project` is optional. Remember the stdio caveats above: this studio is separate from one you
run with the UI.

## Other clients

Any MCP client works: protocol version `2025-06-18`, with tools, resources and prompts. Point
it at `http://127.0.0.1:7340/mcp`, or run `nervess-studio --stdio` as its command.

## What agents' edits look like to you

- **They are commands**, like yours: every agent edit goes through the same path as the UI, so
  each tool call that edits is one undo step. Ctrl+Z undoes the last step, whoever made it
  ([Action log](action-log.md#undo-and-agents)).
- **They appear in the [action log](action-log.md)** under the agent's name: the `clientInfo`
  name the client sends when it connects (else `mcp`), with source `mcp`. Filter by agent, and
  watch the **undone** count: agent edits you undo right away are the clearest signal agents
  read back as your taste.
- **You see them live** (over HTTP): the playlist, piano roll, mixer and rack update as the
  agent works.
- Agents cannot hear; they check their work by rendering offline and reading the analysis
  (levels and loudness over time). Your own plays, auditions, preset browsing and undos are
  logged so agents can learn what you like.
