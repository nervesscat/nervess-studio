# Example agents

Scripts that drive nervess-studio over its HTTP MCP endpoint, stdlib Python 3.10+ or plain Node 22+. Start
the studio first (`nervess-studio`, or `cargo run -p studio-server -- --no-audio` headless);
they talk to `http://127.0.0.1:7340/mcp` unless you pass `--url` or set `NERVESS_STUDIO_MCP`.

| Script | What it does |
| --- | --- |
| [`mcp_client.py`](mcp_client.py) | A minimal MCP client: `initialize` with a name (your edits are logged under it), `call(tool, args)`, `resource(uri)`, `prompt(name, ...)`; a failing tool raises `ToolError` with the server's message |
| [`build_song.py`](build_song.py) | A 32-bar synthwave song end to end: read the project and the taste profile, plan, set tempo and section markers in one `execute`, write pads, arpeggio, drums, bass and a lead hook, add effects, mix, then render and analyse and fix the levels until the peak is under -1 dBFS (`--fresh` clears the project first) |
| [`inbox_agent.py`](inbox_agent.py) | Answers the human's agent inbox: does the plain requests ("make the bass louder", "mute the arp", "tempo 96"), marks them handled with a reply the UI shows, leaves the rest open (`--watch 5` keeps checking) |
| [`status.ts`](status.ts) | TypeScript, no dependencies (`node --experimental-strip-types`): a complete MCP client class, then the project summary, a render's peak and loudness, and the open inbox |

```sh
python3 agent/examples/build_song.py --fresh
curl -s -X POST localhost:7340/api/inbox -H 'content-type: application/json' \
     -d '{"text": "make the Bass louder"}'
python3 agent/examples/inbox_agent.py
```

Every edit they make is one undoable step in the studio's history, shown in the action log.
