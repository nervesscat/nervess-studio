# The dev error log

Warnings, errors and panics the studio raises, in one place, each linked to the action-log
entry it came after. It is for debugging: nothing in the normal UI shows it, and it never reaches
the action log or the taste profile.

## What is captured

Each record is one JSON line in `<data dir>/logs/errors.jsonl` (rotated at 8 MiB, three kept):

- `ts_ms`, `level` (`warn`, `error`, `panic`), `source` (`server`, `engine`, `audio-thread`,
  `host`, `mcp`, `files`, `ui`, `desktop`, `other`), `message`;
- `context`: what was going on (the target, the call site, the plugin host, the page's URL, and so on);
- `backtrace`, for panics;
- `version` and `git_sha` (when built from a checkout), `session` (one per run of the studio);
- `action_seq`: the seq of the last action-log entry written when it happened, and
  `action_paused` when the action log was paused then (nothing after `action_seq` was recorded);
- `fingerprint`: the same problem gets the same fingerprint, with the numbers in the message
  replaced, so repeats group together;
- `id`: names the record for `dev_error_context`.

Where each comes from:

- warnings and errors from the studio's own crates (`tracing`);
- panics on any thread, with a backtrace (a panic hook);
- a muted block of NaN or infinity on the audio thread, and a plugin that stops finishing
  blocks, both queued from the audio thread without locks or allocation and written by a
  drainer thread every half second (a full queue counts what it dropped);
- a plugin host process that exits without being asked to;
- the page's uncaught errors, unhandled rejections and render errors, posted to
  `POST /api/dev/errors` (at most 60 a minute on the server, 100 per page load and one per
  message per 10 seconds in the page).

Not captured: audio-stream xruns (they arrive on the stream's error callback, which is not the
audio thread), and the desktop shell's own `desktop.log`, which is still a separate file. A studio
run with `log.dir` set somewhere else writes its error log there, and the endpoints and tools
above read `<data dir>/logs/` and so do not see it.

## Reading it

- HTTP: `GET /api/dev/errors?since=&level=&source=&limit=&group=true`, `POST /api/dev/errors/clear`.
- MCP (dev tools, marked as such in their descriptions): `dev_errors` (grouped by fingerprint, or
  `ungrouped=true`), `dev_error_context` (one error by `id`, with the action-log entries
  around its `action_seq`), and `dev_errors_clear`.
- CLI: `nervess errors` (the groups; `--ungrouped`, `--level`, `--source`, `--since`, `--limit`),
  `nervess errors --follow` (new records as they are written), and
  `nervess errors --with-actions <id> [--around 5]`.

## How an agent uses it when debugging

1. Reproduce the problem in a clean run: `dev_errors_clear`, then do the thing.
2. `dev_errors`: the groups, most recent first. A group's `last_id` names its latest record.
3. `dev_error_context` with that id: the error and the five actions before and after it. The
   actions show what the person or an agent did just before it failed; `action_paused: true`
   means the action log was paused, so nothing after that seq is there.
4. Reproduce it again, or read the backtrace in the record, and fix the cause. The fingerprint
   tells you whether a later run still hits the same problem.

## How a developer tries it locally

Run `make dev` (the server and the UI). Trigger an error: a bad request to the API, a render
error, a panic in a route, or a plugin that crashes if you have one loaded. Then run
`nervess errors` in another terminal, or `nervess errors --follow` before you trigger it. The
records are the same as the ones agents read.

## Keeping it cheap

The file is bounded (rotated, three old files kept). The audio thread only pushes fixed-size
events into a ring that holds 64 or 16 of them; a full ring drops and counts. The browser
reports are rate-limited on the server, so a page that loops cannot fill the log.
