# Running the studio server

The `nervess-studio` binary is the studio: the engine, the HTTP API the UI talks to, live
updates over `/ws` and MCP for agents at `/mcp` (or over stdin/stdout with `--stdio`). This
page covers how to configure it, open it to other machines safely, read its logs and stop it.
`nervess-studio --help` lists every option.

## The config file

The studio reads `config.toml` from the platform's config folder:

| Platform | Path |
| --- | --- |
| Linux, macOS | `$XDG_CONFIG_HOME/nervess-studio/config.toml`, else `~/.config/nervess-studio/config.toml` |
| Windows | `%APPDATA%\nervess-studio\config.toml` |

`--config <file>` or `NERVESS_STUDIO_CONFIG` names another file. A missing default file is
fine (everything defaults); a named file that is missing, a key the studio does not know or a
value of the wrong kind stops the start with a one-line error. Flags always win over the file.

```toml
port = 7340                  # 0 picks a free port
bind = "127.0.0.1"           # an address beyond localhost needs a token
data_dir = "~/Music/nervess-studio"
auth_token_file = "~/.config/nervess-studio/token"   # or auth_token = "..."
allowed_origins = ["https://studio.example.com"]
max_body_mb = 64

[audio]
enabled = true               # false: play on a silent clock
device = "USB Audio"         # an output by name; default: the system's
buffer_size = 256            # frames; default: the device's

[plugins]
paths = ["~/plugins"]        # looked in before the standard CLAP/VST3 folders

[autosave]
enabled = true
interval_secs = 60

[log]
level = "info"               # error, warn, info, debug, trace
dir = "~/logs/nervess"       # default: logs in the data dir
```

`nervess-studio --print-config` prints the options in effect (defaults, file and flags
together) in this format, without the token: a good start for your own file.
`nervess-studio --write-config` writes exactly that to the config file when there is none yet
(it never overwrites one), so `nervess-studio --write-config --port 9000 --buffer-size 128`
makes a file that starts the studio that way from then on.

| Key | Flag | Default |
| --- | --- | --- |
| `port` | `--port <n>` | 7340 |
| `bind` | `--bind <ip>` | 127.0.0.1 |
| `data_dir` | `--data <dir>` | the platform's data folder |
| `auth_token`, `auth_token_file` | `--token <secret>`, `--token-file <file>`, `NERVESS_STUDIO_TOKEN` | none |
| `allowed_origins` | `--allow-origin <origin>` (repeatable) | none |
| `max_body_mb` | `--max-body-mb <n>` | 64 |
| `audio.enabled` | `--no-audio`, `NERVESS_STUDIO_NO_AUDIO=1` | true |
| `audio.device` | `--audio-device <name>` | the system's default |
| `audio.buffer_size` | `--buffer-size <frames>` | the device's default |
| `plugins.paths` | `--plugin-path <dir>` (repeatable, added to the file's) | none |
| `autosave.enabled`, `autosave.interval_secs` | `--autosave <secs>`, `--no-autosave` | every 60 s |
| `log.level` | `--log-level <level>` (`RUST_LOG` overrides) | info |
| `log.dir` | `--log-dir <dir>` | `logs` in the data dir |

### The audio output

`GET /api/audio/devices` lists the outputs there are. `POST /api/audio` with
`{"action": "reopen", "device": "USB Audio", "buffer_size": 128}` switches while playing
(`""` and `0` go back to the defaults); add `"remember": true` to write the choice into
`[audio]` in the config file for the next start. Your comments and other keys are kept. A
device that is not there falls back to the default one; a buffer size the device cannot do is
clamped to what it can.

## Opening the studio to other machines

By default the studio only listens on 127.0.0.1 and only answers requests addressed to
localhost, so a web page you visit cannot reach it, even by renaming its own site to
127.0.0.1 (DNS rebinding).

To use it from another machine (a tablet on the LAN, an agent on a server), give it a token
and an address:

```sh
head -c 32 /dev/urandom | base64 > ~/.config/nervess-studio/token
chmod 600 ~/.config/nervess-studio/token
nervess-studio --bind 0.0.0.0 --token-file ~/.config/nervess-studio/token
```

The studio refuses to bind beyond localhost without a token. With one, every request needs it:

- **MCP clients and scripts** send `Authorization: Bearer <token>`.
- **A browser** opens `http://<host>:7340/?token=<token>` once: the studio sets a cookie and
  sends the browser on to the same page without the token in the address bar.
- **WebSockets** from outside a browser can add `?token=<token>` to the URL.

Ten wrong tokens from one address within a minute get `429 Too Many Requests` until the minute
has passed. The token travels in plain HTTP: on an untrusted network, put the studio behind a
TLS proxy (Caddy, nginx) or an SSH tunnel (`ssh -L 7340:localhost:7340 host`).

Browsers on other sites are refused (403) unless their origin is the studio's own, a localhost
one (the UI's dev server, the desktop app) or listed in `allowed_origins`; those get CORS
headers. Request bodies over `max_body_mb` get 413 (sample uploads have their own limit).

## Logs

The studio's own log (what the server did and what went wrong; the action log of your edits
is separate) goes to stderr and to one file per day in the log folder,
`studio.YYYY-MM-DD.log`, one JSON object per line. The last 14 days are kept
(`keep_days` under `[log]`, `--log-keep-days`).

The level applies to the studio's crates (dependencies log warnings and errors). Raise it
while the studio runs to chase a problem, without losing the state that shows it:

```sh
curl -X POST localhost:7340/api/server/log-level -H 'content-type: application/json' \
     -d '{"level": "debug"}'
```

On Linux and macOS, `kill -HUP <pid>` re-reads the config file and applies its `log.level`
at once; other changed keys are logged as waiting for the next start.

At `debug` every HTTP request is logged with its status and duration. `GET /api/health`
answers `{"ok": true, ...}` without the token, for a supervisor or load balancer. `GET /api/server`
shows the version, address, uptime, config file, folders and the level in effect.

## One studio per data folder

Two studios on the same data folder would interleave their action logs and overwrite each
other's autosaves, so the second one stops with a message naming the first (its process id
and address). Stop it, or start the new one with another `--data` folder.

## Stopping

Ctrl-C or SIGTERM stops the studio cleanly: it autosaves unsaved changes first, tells every
open UI (`{type: "shutdown"}` on `/ws`) and closes it, lets requests in flight finish for up
to 5 seconds, autosaves anything that changed meanwhile and writes `session_end` to the
action log. MCP over stdio does the same when stdin closes or on Ctrl-C. To get the autosave
back, open it from the **Autosaves** list in the Open dialog (see [Files](files.md)).
