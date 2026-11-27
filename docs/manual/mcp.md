# Agents (MCP)

The studio is an MCP server: an agent can read the project, create tracks, write notes, set
parameters, mix, render and analyse the result, and read the action log. This page is about
connecting one. The tools themselves are in the [MCP tool reference](mcp/README.md); how an
agent should work is in the [agent guide](../agents/README.md).

## Two ways to connect

| Transport | Address | Use it when |
| --- | --- | --- |
| HTTP | `http://127.0.0.1:7340/mcp` | The studio is running and you want to work alongside the agent in the UI. **Recommended.** |
| stdio | `nervess-studio --stdio` | The client starts the command: a studio of its own with no UI, or a relay to the one that is running. |

**HTTP** shares the running studio: the agent edits the project you have open, and you see
every change live. It is MCP over streamable HTTP with plain JSON replies: `POST /mcp` (GET is
not supported); the `initialize` reply carries an `mcp-session-id` header that later requests
send back. The studio listens on 127.0.0.1 only.

**The address is fixed.** Both the desktop app and the `nervess-studio` server listen on port
7340 by default, so one registration keeps working across restarts. The desktop app takes 7340
when it is free and a free port when it is not (for example while a headless `nervess-studio`
runs with another `--data` dir); `--port <n>` (or `port = <n>` in the config file) pins it
elsewhere, and then a taken port is an error rather than a move. `--port 0` picks any free one.
Where the studio really is, is always in the data dir's **`studio.lock`**: while a studio runs
it holds that file locked and writes `pid <n> on http://127.0.0.1:<port>` into it (a stale file
from a crash is not believed: only a held lock counts). A client or script that wants the
address reads it from there (default `~/.local/share/nervess-studio/studio.lock`).

**stdio** is one JSON-RPC message per line on stdin/stdout, until stdin closes. With **no studio
running** in the data dir it starts one in that process: it opens the data dir (`--data`) and the
project given with `--project` (else an empty one), and writes to the same action log, but it
does not serve the UI and does not autosave. Nothing it does is saved to a project file unless
you load the result yourself. With a **studio running** in that data dir (the desktop app, or
`nervess-studio`), `nervess-studio --stdio` does not start a second one: it relays to the
running studio's `/mcp` (the address in `studio.lock`), so the agent edits the project open in
the app. If the studio restarts, the relay finds it again at its new address and starts a new
MCP session on it, so a client registered as `nervess-studio --stdio` keeps working across app
restarts, whatever port the app took. A studio started with `--token` needs the same token for
the relay (`--token`, `--token-file` or `NERVESS_STUDIO_TOKEN`). `--project`, the audio flags and
the like do not apply to a relay: the running studio's project is the one used.

Start order: one studio holds a data dir at a time. A `nervess-studio --stdio` that starts while
no studio is running becomes that studio, and the desktop app cannot start on the same data dir
until it ends (the app says which process is in the way). So open the app first, or register the
HTTP address, which has no start order: the client simply connects when the app is up.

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

stdio instead (the client starts `nervess-studio --stdio`: a relay to the running studio or the
desktop app, else a studio of its own):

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

`--project` is optional, and used only when no studio is running: with the desktop app open,
this command relays to it (see above).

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
