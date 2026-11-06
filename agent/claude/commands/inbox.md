---
description: Answer the requests the human left in the nervess-studio agent inbox
---

Answer the nervess-studio agent inbox.

Use the nervess-studio skill and follow the `answer_inbox` prompt from the nervess-studio MCP
server. In short: call `inbox` for the open requests, oldest first. For each:
read the project (`describe_project`) and anything the request is about, do what it asks in
few undoable steps, check the result with `render_and_analyze` when it changes the sound, then
`inbox_done` with the request's id and a one or two sentence reply saying what you did (or why
you could not, and what you need). Do not mark a request done that you did not do. Finish by
listing each request and your reply.
