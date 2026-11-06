//! Cross-cutting tests that span crates. Nothing here ships: the tests live in `tests/`:
//! - `server_*`: the studio server end to end over a real socket (HTTP API, WebSocket, MCP),
//! - `commands_prop`: property tests for every `Command` (undo is exact, random edits never
//!   panic, serde round-trips),
//! - `devices_render`: every registered instrument and effect renders notes cleanly.
