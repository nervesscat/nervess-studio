# Agent kit

Everything an outside agent needs to work in nervess-studio. The MCP server itself lives in
`crates/studio-mcp`; the guide for agents is [`docs/agents/`](../docs/agents/README.md).

| Folder | What |
| --- | --- |
| [`claude/`](claude/) | A Claude Code plugin: `.mcp.json` that starts `nervess-studio --stdio`, the commands `/compose`, `/mix-review`, `/remix`, `/sound` and `/inbox`, and a skill (`skills/nervess-studio/SKILL.md`) teaching the workflow: inspect, plan, build with batched `execute`, render and analyse, iterate, respect the human's taste |
| [`examples/`](examples/) | Python agents over the HTTP MCP: a minimal client, a song built end to end with render-and-fix, and an inbox answerer |

## Claude Code

With `nervess-studio` on your `PATH` (from a checkout: `cargo install --path crates/studio-server`):

```sh
claude --plugin-dir agent/claude
```

The stdio session is private to the agent. To edit the project open in the studio's UI, start
the studio (`nervess-studio`, port 7340) and point Claude Code at its HTTP endpoint instead:

```sh
claude mcp add --transport http nervess-studio http://127.0.0.1:7340/mcp
```

The skill works the same over either transport.
