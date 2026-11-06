# nervess-studio

A DAW built for humans and AI agents alike. Retro synths and effects, plugin hosting, a dense
professional interface, and an MCP server through which agents compose, edit and mix. Every
action, human or agent, is logged, so agents can learn the human's taste.

- Studio: `cargo run -p studio-server` → http://127.0.0.1:7340 (MCP at `/mcp`, or `--stdio`)
- UI: `cd ui && pnpm install && pnpm dev`

See `docs/ARCHITECTURE.md` and `docs/ROADMAP.md`.
