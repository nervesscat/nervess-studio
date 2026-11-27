//! The studio process as a library: holds the open session and serves
//! - the UI's HTTP API under `/api` and live updates on `/ws` ([`routes`], one module per area),
//! - the MCP server over streamable HTTP at `/mcp`, or over stdio ([`run_stdio`]),
//! - the built UI at `/` when `ui/dist` exists.
//!
//! The `nervess-studio` binary and the desktop shell both start it with [`start`]. Every route
//! and message is listed in `PROTOCOL.md` next to this crate.

pub mod autosave;
pub mod banks;
pub mod bridge;
pub mod cli;
pub mod config;
pub mod console_events;
pub mod datalock;
pub mod info;
pub mod io;
pub mod logging;
pub mod plugins;
pub mod reconnect;
pub mod routes;
pub mod security;
pub mod state;
pub mod stdio;
pub mod surface;
pub mod transport;

#[cfg(test)]
mod controllers_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod io_tests;
#[cfg(test)]
mod tests;

use serde_json::json;
use state::{AppState, Studio};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use studio_core::{Actor, Project, Session, Source};
use studio_log::ActionLog;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// The port an agent registers: the server's default, and the desktop app's when it is free.
pub const DEFAULT_PORT: u16 = 7340;

/// The desktop app's port and whether it may move: `--port` (`flag`), else the config file's
/// `port`, else [`DEFAULT_PORT`]. A port that was asked for is the address the user registered
/// somewhere, so a taken one is an error naming it; the default one is taken when it is free
/// and a free one is used when it is not (the lock file says which).
pub fn desktop_port(flag: Option<u16>, config: Option<u16>) -> (u16, bool) {
    match flag.or(config) {
        Some(port) => (port, false),
        None => (DEFAULT_PORT, true),
    }
}

/// Listens on `opts.port`, or on a free port when it is taken and `opts.port_fallback` says so.
async fn listen(opts: &Options) -> anyhow::Result<tokio::net::TcpListener> {
    let at = |port| SocketAddr::new(opts.bind, port);
    match tokio::net::TcpListener::bind(at(opts.port)).await {
        Err(e) if opts.port_fallback && e.kind() == std::io::ErrorKind::AddrInUse => {
            tracing::warn!(
                "{} is in use: listening on a free port instead",
                at(opts.port)
            );
            let l = tokio::net::TcpListener::bind(at(0))
                .await
                .map_err(|e| bind_error(at(0), e))?;
            Ok(l)
        }
        l => l.map_err(|e| bind_error(at(opts.port), e)),
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    /// 0 picks a free port.
    pub port: u16,
    /// When `port` is taken, listen on a free port instead of failing (the desktop app's own
    /// choice of port, see [`desktop_port`]). Where it ended up is [`Running::addr`] and the
    /// data dir's lock file.
    pub port_fallback: bool,
    pub data: PathBuf,
    pub project: Option<PathBuf>,
    pub ui: Option<PathBuf>,
    pub stdio: bool,
    /// `Silent` plays on a clock instead of the audio device (`--no-audio`).
    pub audio: transport::AudioMode,
    /// The address to listen on (`--bind`); 127.0.0.1 by default.
    pub bind: IpAddr,
    /// The audio API by name (`--audio-host`: alsa, jack, ...); `None` is the platform's default.
    pub audio_host: Option<String>,
    /// The sample rate in Hz (`--sample-rate`); `None` is the device's default.
    pub sample_rate: Option<u32>,
    /// The output device by name (`--audio-device`); `None` is the system's default.
    pub audio_device: Option<String>,
    /// A fixed audio buffer size in frames (`--buffer-size`); `None` is the profile's (256, or 1024 in Draft).
    pub buffer_size: Option<u32>,
    /// The live path's performance profile, from `[performance]` in the config file.
    pub profile: studio_engine::profile::Profile,
    /// Folders looked in for plugins before the standard ones (`--plugin-path`, repeatable).
    pub plugin_paths: Vec<PathBuf>,
    /// Seconds between autosaves of unsaved changes (`--autosave <secs>`); 0 turns it off.
    pub autosave_secs: u64,
    /// The token every HTTP, WebSocket and MCP request must carry (`--token`,
    /// `NERVESS_STUDIO_TOKEN`); required to bind beyond localhost. See [`security`].
    pub auth_token: Option<String>,
    /// Browser origins allowed besides the studio's own and loopback ones (`--allow-origin`).
    pub allowed_origins: Vec<String>,
    /// The largest request body accepted, in MB (`--max-body-mb`).
    pub max_body_mb: u64,
    /// The server log's level (`--log-level`): error, warn, info, debug or trace.
    pub log_level: String,
    /// Where the rotating log files go (`--log-dir`); `None` is `logs` in the data dir.
    pub log_dir: Option<PathBuf>,
    /// Daily log files kept (`--log-keep-days`).
    pub log_keep_days: usize,
    /// The config file [`Options::load`] read, when there was one.
    pub config_file: Option<PathBuf>,
    /// The folder of sample sets that ship with the app (the desktop shell's resources); the
    /// library lists them as installed. `None`: [`banks`] looks next to the executable, then in
    /// what the binary carries (`embed-banks`).
    pub banks: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            port_fallback: false,
            data: default_data_dir(),
            project: None,
            ui: None,
            stdio: false,
            audio: if std::env::var_os("NERVESS_STUDIO_NO_AUDIO").is_some_and(|v| !v.is_empty()) {
                transport::AudioMode::Silent
            } else {
                transport::AudioMode::Auto
            },
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            audio_host: None,
            sample_rate: None,
            audio_device: None,
            buffer_size: None,
            profile: Default::default(),
            plugin_paths: Vec::new(),
            autosave_secs: 60,
            auth_token: std::env::var("NERVESS_STUDIO_TOKEN")
                .ok()
                .filter(|t| !t.is_empty()),
            allowed_origins: Vec::new(),
            max_body_mb: 64,
            log_level: "info".into(),
            log_dir: None,
            log_keep_days: logging::KEEP_FILES,
            config_file: None,
            banks: None,
        }
    }
}

impl Options {
    /// The defaults, then the config file (`--config <file>`, else `NERVESS_STUDIO_CONFIG`,
    /// else [`config::default_config_path`] when it exists), then the flags of
    /// [`Options::from_args`] on top. A broken config file is an error.
    pub fn load(args: impl IntoIterator<Item = String>) -> anyhow::Result<Self> {
        let args: Vec<String> = args.into_iter().collect();
        let named = args
            .iter()
            .position(|a| a == "--config")
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("NERVESS_STUDIO_CONFIG")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
            });
        let file = named.clone().unwrap_or_else(config::default_config_path);
        let cfg = config::Config::load(&file, named.is_some())?;
        let mut o = Self {
            config_file: file.exists().then_some(file),
            ..Self::default()
        };
        o.apply_config(&cfg);
        if let Some(f) = &cfg.auth_token_file {
            o.auth_token = Some(security::read_token_file(f)?);
        }
        let bad = o.apply_args(args);
        if !bad.is_empty() {
            anyhow::bail!("{} (see --help)", bad.join("; "));
        }
        if !logging::valid_level(&o.log_level) {
            anyhow::bail!(
                "log.level {:?} is not error, warn, info, debug or trace",
                o.log_level
            );
        }
        Ok(o)
    }

    /// Where the rotating log files go: `log_dir`, else `logs` in the data dir.
    pub fn log_dir(&self) -> PathBuf {
        self.log_dir
            .clone()
            .unwrap_or_else(|| logging::default_dir(&self.data))
    }

    /// Takes every key the config file sets.
    pub fn apply_config(&mut self, c: &config::Config) {
        if let Some(p) = c.port {
            self.port = p;
        }
        if let Some(b) = c.bind {
            self.bind = b;
        }
        if let Some(d) = &c.data_dir {
            self.data = d.clone();
        }
        if c.audio.enabled == Some(false) {
            self.audio = transport::AudioMode::Silent;
        }
        if c.audio.host.is_some() {
            self.audio_host = c.audio.host.clone();
        }
        if c.audio.sample_rate.is_some() {
            self.sample_rate = c.audio.sample_rate;
        }
        if c.audio.device.is_some() {
            self.audio_device = c.audio.device.clone();
        }
        if c.audio.buffer_size.is_some() {
            self.buffer_size = c.audio.buffer_size;
        }
        if let Some(p) = c
            .performance
            .profile
            .as_deref()
            .and_then(studio_engine::profile::Profile::parse)
        {
            self.profile = p;
        }
        self.plugin_paths.extend(c.plugins.paths.iter().cloned());
        if let Some(secs) = c.autosave.interval_secs {
            self.autosave_secs = secs;
        }
        if c.autosave.enabled == Some(false) {
            self.autosave_secs = 0;
        }
        if let Some(t) = c.auth_token.as_ref().filter(|t| !t.is_empty()) {
            self.auth_token = Some(t.clone());
        }
        if let Some(o) = &c.allowed_origins {
            self.allowed_origins.extend(o.iter().cloned());
        }
        if let Some(mb) = c.max_body_mb {
            self.max_body_mb = mb;
        }
        if let Some(l) = &c.log.level {
            self.log_level = l.clone();
        }
        if c.log.dir.is_some() {
            self.log_dir = c.log.dir.clone();
        }
        if let Some(k) = c.log.keep_days {
            self.log_keep_days = k;
        }
    }

    /// `--port <n>`, `--bind <ip>`, `--data <dir>`, `--project <file>`, `--ui <dir>`,
    /// `--stdio`, `--no-audio`, `--audio-device <name>`, `--buffer-size <frames>`,
    /// `--plugin-path <dir>` (repeatable), `--autosave <secs>` (0: off), `--no-autosave`,
    /// `--token <secret>`, `--allow-origin <origin>` (repeatable), `--max-body-mb <n>`,
    /// `--log-level <level>`, `--log-dir <dir>`.
    /// `--config <file>` is read by [`Options::load`]; here it is skipped. No config file.
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        let mut a = Self::default();
        for problem in a.apply_args(args) {
            eprintln!("{problem}");
        }
        a
    }

    /// Applies the flags; returns what it could not understand (unknown flags, bad values).
    fn apply_args(&mut self, args: impl IntoIterator<Item = String>) -> Vec<String> {
        let a = self;
        let mut bad = Vec::new();
        let mut it = args.into_iter().peekable();
        while let Some(arg) = it.next() {
            // A flag's value; a missing one is a problem.
            let mut value = |bad: &mut Vec<String>| {
                let v = it.next();
                if v.is_none() {
                    bad.push(format!("{arg} needs a value"));
                }
                v
            };
            fn parsed<T: std::str::FromStr>(
                flag: &str,
                v: Option<String>,
                bad: &mut Vec<String>,
            ) -> Option<T> {
                let v = v?;
                let p = v.parse().ok();
                if p.is_none() {
                    bad.push(format!("{flag}: {v:?} is not a valid value"));
                }
                p
            }
            match arg.as_str() {
                "--port" => {
                    if let Some(p) = parsed(&arg, value(&mut bad), &mut bad) {
                        a.port = p;
                    }
                }
                "--data" => {
                    if let Some(d) = value(&mut bad) {
                        a.data = d.into();
                    }
                }
                "--project" => a.project = value(&mut bad).map(PathBuf::from),
                "--ui" => a.ui = value(&mut bad).map(PathBuf::from),
                "--stdio" => a.stdio = true,
                "--no-audio" => a.audio = transport::AudioMode::Silent,
                "--bind" => {
                    if let Some(b) = parsed(&arg, value(&mut bad), &mut bad) {
                        a.bind = b;
                    }
                }
                "--audio-device" => a.audio_device = value(&mut bad),
                "--audio-host" => a.audio_host = value(&mut bad).filter(|h| !h.is_empty()),
                "--sample-rate" => match parsed::<u32>(&arg, value(&mut bad), &mut bad) {
                    Some(r) if !config::RATE_RANGE.contains(&r) => {
                        bad.push(format!("--sample-rate {r} is outside 8000-384000 Hz"))
                    }
                    Some(r) => a.sample_rate = Some(r),
                    None => {}
                },
                "--buffer-size" => match parsed::<u32>(&arg, value(&mut bad), &mut bad) {
                    Some(0) => bad.push("--buffer-size must be at least 1".into()),
                    Some(n) => a.buffer_size = Some(n),
                    None => {}
                },
                "--plugin-path" => a.plugin_paths.extend(value(&mut bad).map(PathBuf::from)),
                "--autosave" => {
                    if let Some(s) = parsed(&arg, value(&mut bad), &mut bad) {
                        a.autosave_secs = s;
                    }
                }
                "--no-autosave" => a.autosave_secs = 0,
                "--log-level" => {
                    if let Some(l) = value(&mut bad) {
                        if logging::valid_level(&l) {
                            a.log_level = l;
                        } else {
                            bad.push(format!(
                                "--log-level: {l:?} is not error, warn, info, debug or trace"
                            ));
                        }
                    }
                }
                "--log-dir" => a.log_dir = value(&mut bad).map(PathBuf::from),
                "--log-keep-days" => {
                    if let Some(k) = parsed(&arg, value(&mut bad), &mut bad) {
                        a.log_keep_days = k;
                    }
                }
                "--token" => a.auth_token = value(&mut bad).filter(|t| !t.is_empty()),
                "--token-file" => {
                    if let Some(f) = value(&mut bad) {
                        match security::read_token_file(std::path::Path::new(&f)) {
                            Ok(t) => a.auth_token = Some(t),
                            Err(e) => bad.push(e.to_string()),
                        }
                    }
                }
                "--allow-origin" => a.allowed_origins.extend(value(&mut bad)),
                "--max-body-mb" => {
                    if let Some(mb) = parsed(&arg, value(&mut bad), &mut bad) {
                        a.max_body_mb = mb;
                    }
                }
                "--config" => {
                    value(&mut bad);
                }
                // Read by the binary before the options.
                "--print-config" | "--write-config" => {}
                // A project file on its own (file managers, `nervess-studio song.nervess`).
                p if !p.starts_with('-') && a.project.is_none() => {
                    a.project = Some(PathBuf::from(p))
                }
                _ => bad.push(format!("unknown argument {arg}")),
            }
        }
        bad
    }
}

/// `nervess-studio --help`: every option.
pub const USAGE: &str = cli::HELP;

/// Where the action log, autosaves, samples and bounces live: `%APPDATA%\nervess-studio` on
/// Windows, `~/Library/Application Support/nervess-studio` on macOS, else
/// `$XDG_DATA_HOME/nervess-studio` or `~/.local/share/nervess-studio`.
pub fn default_data_dir() -> PathBuf {
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let dir = if cfg!(windows) {
        var("APPDATA").or_else(|| var("USERPROFILE").map(|h| h.join("AppData").join("Roaming")))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share")))
    };
    dir.map_or_else(
        || PathBuf::from(".nervess-studio"),
        |d| d.join("nervess-studio"),
    )
}

/// Opens the data dir, the action log and the project (`--project`), and logs `session_start`
/// with the full starting state, so the action log can be replayed from here.
pub fn open_studio(opts: &Options) -> anyhow::Result<Studio> {
    std::fs::create_dir_all(&opts.data)?;
    let log = ActionLog::open(opts.data.join("actions.jsonl"))?;
    let session = Session::new(Project::default()).with_sink(Box::new(log));
    let mut studio = Studio::new(session, opts.data.clone());
    if let Some(path) = &opts.project {
        let project = studio_files::project::open(path)?;
        let name = project.name.clone();
        studio.load(project, Some(path.clone()), &Actor::human(), Source::Api);
        if let Err(e) = studio_files::project::add_recent(&opts.data, path, &name) {
            tracing::warn!("recent projects: {e}");
        }
    }
    let detail = json!({
        "project": studio.session.project(),
        "path": studio.path,
        "version": env!("CARGO_PKG_VERSION"),
    });
    studio
        .session
        .note_event(&Actor::human(), Source::Api, "session_start", detail);
    Ok(studio)
}

/// MCP over stdin/stdout until stdin closes.
pub async fn run_stdio(opts: &Options) -> anyhow::Result<()> {
    run_stdio_until(opts, std::future::pending()).await
}

/// MCP over stdin/stdout until stdin closes or `shutdown` resolves; then autosaves unsaved
/// changes and logs `session_end`, like the HTTP server.
pub async fn run_stdio_until(
    opts: &Options,
    shutdown: impl std::future::Future<Output = ()>,
) -> anyhow::Result<()> {
    // Beside a running studio (the desktop app, or the server), serve its project instead of
    // starting a second studio that cannot share the data dir.
    if let Some(url) = datalock::holder(&opts.data).and_then(|h| h.url) {
        eprintln!("nervess-studio: bridging MCP on stdio to the studio at {url}");
        let target = bridge::Target {
            data: opts.data.clone(),
            url,
            token: opts.auth_token.clone(),
        };
        return bridge::serve_until(
            target,
            tokio::io::BufReader::new(tokio::io::stdin()),
            tokio::io::stdout(),
            shutdown,
        )
        .await;
    }
    let _lock = datalock::DataLock::acquire(&opts.data, "MCP over stdio")?;
    apply_process_settings(opts);
    stdio::run_until(open_studio(opts)?, shutdown).await
}

/// The settings that live process-wide rather than in the studio: where settings are written
/// back to, the extra plugin folders and the audio output asked for. Both the HTTP server and
/// MCP over stdio start with them.
fn apply_process_settings(opts: &Options) {
    config::set_active_file(
        opts.config_file
            .clone()
            .unwrap_or_else(config::default_config_path),
    );
    studio_host::scan::set_extra_paths(opts.plugin_paths.clone());
    transport::set_output(opts.audio_device.clone(), opts.buffer_size);
    transport::set_startup_profile(opts.profile);
    // Projects link banks as `soundbank:<id>/<file>`; the multisampler finds them here. Both the
    // HTTP and the stdio server need it before the first render.
    banks::install(opts);
    studio_soundbank::Library::open(&opts.data).install_resolver();
}

/// A listen failure that says what to do: a taken port is usually another studio.
fn bind_error(addr: SocketAddr, e: std::io::Error) -> anyhow::Error {
    if e.kind() == std::io::ErrorKind::AddrInUse {
        anyhow::anyhow!(
            "{addr} is in use (is another nervess studio running?): pick another port with \
             --port <n>, or --port 0 for any free one"
        )
    } else {
        anyhow::anyhow!("cannot listen on {addr}: {e}")
    }
}

/// How long [`Running::shutdown`] waits for requests in flight before closing connections.
pub const DRAIN: std::time::Duration = std::time::Duration::from_secs(5);

/// A running studio server.
pub struct Running {
    /// Where it listens (with the real port when 0 was asked for).
    pub addr: SocketAddr,
    pub state: AppState,
    stop: oneshot::Sender<()>,
    task: JoinHandle<std::io::Result<()>>,
    /// The transport ticker and the autosave loop, stopped with the server.
    background: Vec<JoinHandle<()>>,
    /// This studio's hold on its data dir, let go after the last autosave.
    _lock: datalock::DataLock,
}

impl Running {
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Stops cleanly: autosaves unsaved changes first (so nothing is lost whatever the open
    /// connections do), tells every socket `{type:"shutdown"}` and closes it, lets requests in
    /// flight finish for up to [`DRAIN`], stops the transport and autosave loops, autosaves
    /// what changed meanwhile and logs `session_end`.
    pub async fn shutdown(self) -> anyhow::Result<()> {
        tracing::info!("shutting down");
        routes::files::autosave_if_dirty(&mut self.state.studio.lock().unwrap());
        let _ = self.state.live.send(routes::ws::SHUTDOWN_MSG.into());
        let _ = self.stop.send(());
        let mut task = self.task;
        let served = match tokio::time::timeout(DRAIN, &mut task).await {
            Ok(served) => served,
            Err(_) => {
                tracing::warn!("connections still open after {DRAIN:?}; closing them");
                task.abort();
                Ok(Ok(()))
            }
        };
        for t in &self.background {
            t.abort();
        }
        self.state.audio.lock().unwrap().stop();
        let mut s = self.state.studio.lock().unwrap();
        routes::files::autosave_if_dirty(&mut s);
        s.session
            .note_event(&Actor::human(), Source::Api, "session_end", json!({}));
        studio_files::recovery::end_session(&s.data_dir);
        tracing::info!("stopped");
        served??;
        Ok(())
    }
}

/// Opens the studio and serves it on `opts.bind` (127.0.0.1 by default) in the background.
pub async fn start(opts: &Options) -> anyhow::Result<Running> {
    security::check_bind(opts.bind, opts.auth_token.as_deref())?;
    // The port first: a studio that cannot serve should not log a session or open the device.
    let listener = listen(opts).await?;
    apply_process_settings(opts);
    let lock =
        datalock::DataLock::acquire(&opts.data, &format!("on http://{}", listener.local_addr()?))?;
    transport::set_backend(opts.audio_host.clone(), opts.sample_rate);
    let studio = open_studio(opts)?;
    autosave::begin_session(&opts.data);
    studio_files::recovery::set_default_settings(
        &opts.data,
        studio_files::recovery::Settings {
            interval_secs: opts.autosave_secs.max(1),
            ..Default::default()
        },
    );
    let ui_dir = routes::ui::find_ui_dir(opts.ui.clone());
    let audio = tokio::task::spawn_blocking({
        let mode = opts.audio;
        move || transport::Audio::open(mode)
    })
    .await?;
    let output = audio.info().device.clone();
    let state = AppState::new(studio, audio, ui_dir.clone());
    let addr = listener.local_addr()?;
    plugins::spawn(&state);
    routes::browser::start(&state);
    let mut background = vec![tokio::spawn(transport::run(state.clone()))];
    if opts.autosave_secs > 0 {
        background.push(tokio::spawn(autosave::run(state.clone())));
    }
    background.push(tokio::spawn(io::run(state.clone())));
    let app = routes::app(state.clone())
        .merge(info::router(info::ServerInfo::new(opts, addr)))
        .layer(axum::middleware::from_fn(logging::log_requests));
    let app = security::layer(
        app,
        security::Policy {
            token: opts.auth_token.clone(),
            allowed_origins: opts.allowed_origins.clone(),
            max_body_bytes: usize::try_from(opts.max_body_mb.saturating_mul(1 << 20))
                .unwrap_or(usize::MAX),
        },
    );
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async {
            let _ = stopped.await;
        })
        .await
    });
    tracing::info!(
        "nervess-studio on http://{addr} (MCP at /mcp, data in {}, audio {}, UI {})",
        opts.data.display(),
        output.as_deref().unwrap_or("silent"),
        match ui_dir {
            Some(d) => d.display().to_string(),
            None if routes::ui::embedded() => "embedded".into(),
            None => "not built".into(),
        },
    );
    if opts.auth_token.is_some() {
        tracing::info!(
            "auth token required: open http://{addr}/?token=<token> once in a browser, \
             MCP clients send Authorization: Bearer <token>"
        );
    }
    Ok(Running {
        addr,
        state,
        stop,
        task,
        background,
        _lock: lock,
    })
}

/// Runs the studio in-process until `shutdown` resolves, then stops cleanly (autosave,
/// `session_end`). `on_ready` gets the address it listens on (the real port when 0 was asked
/// for) as soon as it serves: the desktop shell points its window there.
///
/// The binary is `run(&opts, |_| {}, shutdown_signal())`; with `opts.stdio` it serves MCP on
/// stdin/stdout instead, until stdin closes or `shutdown` resolves.
pub async fn run(
    opts: &Options,
    on_ready: impl FnOnce(SocketAddr),
    shutdown: impl std::future::Future<Output = ()>,
) -> anyhow::Result<()> {
    if opts.stdio {
        return run_stdio_until(opts, shutdown).await;
    }
    let running = start(opts).await?;
    on_ready(running.addr);
    let reload = tokio::spawn(reload_on_hangup());
    shutdown.await;
    reload.abort();
    running.shutdown().await
}

/// What re-reading the config file changes while running: the log level now; for other keys
/// that differ from `running`, a note that they apply at the next start. Returns the notes.
pub fn reload_config(running: &config::Config, now: &config::Config) -> Vec<String> {
    let mut notes = Vec::new();
    if let Some(level) = &now.log.level {
        match logging::set_level(level) {
            Ok(()) => {}
            Err(e) => notes.push(format!("log.level: {e}")),
        }
    }
    let mut same_but_level = now.clone();
    same_but_level.log.level = running.log.level.clone();
    if &same_but_level != running {
        notes.push("other changes apply at the next start".into());
    }
    notes
}

/// SIGHUP (Unix) re-reads the config file: the log level changes at once (see
/// [`reload_config`]). Elsewhere it waits forever.
pub async fn reload_on_hangup() {
    #[cfg(unix)]
    {
        let Ok(mut hup) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())
        else {
            return std::future::pending().await;
        };
        let file = config::active_file();
        let mut running = config::Config::load(&file, false).unwrap_or_default();
        while hup.recv().await.is_some() {
            match config::Config::load(&file, false) {
                Ok(now) => {
                    for note in reload_config(&running, &now) {
                        tracing::warn!("config {}: {note}", file.display());
                    }
                    tracing::info!("reloaded config {}", file.display());
                    running = now;
                }
                Err(e) => tracing::error!("reload: {e:#}; keeping the running config"),
            }
        }
    }
    #[cfg(not(unix))]
    std::future::pending::<()>().await
}

/// Ctrl-C, or SIGTERM on Unix; on Windows also Ctrl-Break, closing the console, logoff and
/// shutdown ([`console_events`]).
pub async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = console_events::ended();
    tokio::select! {
        _ = ctrl_c => {}
        _ = term => {}
    }
}

#[cfg(test)]
mod lib_tests {
    use super::*;

    #[test]
    fn reads_options() {
        let args = [
            "--port",
            "0",
            "--data",
            "/tmp/d",
            "--project",
            "a.nervess",
            "--stdio",
            "--no-audio",
        ];
        let o = Options::from_args(args.map(String::from));
        assert_eq!(o.port, 0);
        assert_eq!(o.data, PathBuf::from("/tmp/d"));
        assert_eq!(o.project, Some(PathBuf::from("a.nervess")));
        assert!(o.stdio);
        assert_eq!(o.audio, transport::AudioMode::Silent);
        assert!(default_data_dir().ends_with("nervess-studio"));
    }

    #[test]
    fn usage_lists_every_option() {
        for flag in [
            "--port",
            "--data",
            "--project",
            "--ui",
            "--stdio",
            "--no-audio",
        ] {
            assert!(USAGE.contains(flag), "{flag} missing from --help");
        }
    }

    #[tokio::test]
    async fn a_taken_port_says_so_and_logs_nothing() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let data = std::env::temp_dir().join(format!("studio-taken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let opts = Options {
            port: taken.local_addr().unwrap().port(),
            data: data.clone(),
            audio: transport::AudioMode::Silent,
            ..Default::default()
        };
        let err = start(&opts)
            .await
            .err()
            .expect("the port is taken")
            .to_string();
        assert!(err.contains("in use") && err.contains("--port"), "{err}");
        assert!(!data.join("actions.jsonl").exists());
    }

    #[test]
    fn reads_server_flags() {
        let args = [
            "--bind",
            "0.0.0.0",
            "--audio-device",
            "USB Audio",
            "--buffer-size",
            "128",
            "--plugin-path",
            "/a",
            "--plugin-path",
            "/b",
            "--autosave",
            "15",
        ];
        let o = Options::from_args(args.map(String::from));
        assert_eq!(o.bind, IpAddr::from([0, 0, 0, 0]));
        assert_eq!(o.audio_device.as_deref(), Some("USB Audio"));
        assert_eq!(o.buffer_size, Some(128));
        assert_eq!(o.plugin_paths, [PathBuf::from("/a"), PathBuf::from("/b")]);
        assert_eq!(o.autosave_secs, 15);
        assert_eq!(
            Options::from_args(["--no-autosave".into()]).autosave_secs,
            0
        );
        assert_eq!(Options::default().bind, IpAddr::from([127, 0, 0, 1]));
    }

    #[test]
    fn flags_override_the_config_file() {
        let dir = std::env::temp_dir().join(format!("studio-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        std::fs::write(
            &file,
            "port = 9000\ndata_dir = \"/srv/studio\"\n[audio]\nenabled = false\nbuffer_size = 512\n\
             [plugins]\npaths = [\"/cfg\"]\n[autosave]\nenabled = false\n",
        )
        .unwrap();
        let args = [
            "--config",
            file.to_str().unwrap(),
            "--port",
            "9100",
            "--plugin-path",
            "/cli",
        ];
        let o = Options::load(args.map(String::from)).unwrap();
        assert_eq!(o.port, 9100, "the flag wins");
        assert_eq!(o.config_file.as_ref(), Some(&file));
        assert_eq!(
            o.data,
            PathBuf::from("/srv/studio"),
            "the file fills the rest"
        );
        assert_eq!(o.audio, transport::AudioMode::Silent);
        assert_eq!(o.buffer_size, Some(512));
        assert_eq!(
            o.plugin_paths,
            [PathBuf::from("/cfg"), PathBuf::from("/cli")]
        );
        assert_eq!(o.autosave_secs, 0);
        std::fs::write(&file, "prot = 1").unwrap();
        assert!(Options::load(["--config".into(), file.display().to_string()]).is_err());
        assert!(Options::load([
            "--config".into(),
            dir.join("none.toml").display().to_string()
        ])
        .is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn starts_on_a_free_port_and_shuts_down() {
        let data = std::env::temp_dir().join(format!("studio-start-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let opts = Options {
            port: 0,
            data: data.clone(),
            audio: transport::AudioMode::Silent,
            ..Default::default()
        };
        let running = start(&opts).await.unwrap();
        assert_ne!(running.addr.port(), 0);
        running.shutdown().await.unwrap();
        let log = studio_log::read_all(&data.join("actions.jsonl")).unwrap();
        let events: Vec<_> = log
            .iter()
            .filter_map(|e| match &e.action {
                studio_core::Action::Event { what, .. } => Some(what.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(events, ["session_start", "session_end"]);
    }

    #[tokio::test]
    async fn runs_in_process_until_shutdown() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let data = std::env::temp_dir().join(format!("studio-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let opts = Options {
            port: 0,
            data,
            audio: transport::AudioMode::Silent,
            ..Default::default()
        };
        let (ready_tx, ready_rx) = oneshot::channel();
        let (stop_tx, stop_rx) = oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            run(
                &opts,
                |addr| {
                    let _ = ready_tx.send(addr);
                },
                async {
                    let _ = stop_rx.await;
                },
            )
            .await
        });
        let addr = ready_rx.await.unwrap();
        let mut conn = tokio::net::TcpStream::connect(addr).await.unwrap();
        conn.write_all(
            b"GET /api/transport HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();
        let mut resp = String::new();
        conn.read_to_string(&mut resp).await.unwrap();
        assert!(resp.starts_with("HTTP/1.1 200"), "{resp}");
        assert!(resp.contains(r#""playing":false"#), "{resp}");
        stop_tx.send(()).unwrap();
        server.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_token_guards_every_route_and_public_binds_need_one() {
        let data = std::env::temp_dir().join(format!("studio-auth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let open = Options {
            port: 0,
            data: data.clone(),
            audio: transport::AudioMode::Silent,
            bind: IpAddr::from([0, 0, 0, 0]),
            auth_token: None,
            ..Default::default()
        };
        let e = start(&open).await.err().expect("refused").to_string();
        assert!(e.contains("auth token"), "{e}");
        let opts = Options {
            bind: IpAddr::from([127, 0, 0, 1]),
            auth_token: Some("s3cret".into()),
            ..open
        };
        let running = start(&opts).await.unwrap();
        let url = format!("{}/api/transport", running.url());
        let c = reqwest::Client::new();
        assert_eq!(c.get(&url).send().await.unwrap().status(), 401);
        let ok = c.get(&url).bearer_auth("s3cret").send().await.unwrap();
        assert_eq!(ok.status(), 200);
        let mcp = c
            .post(format!("{}/mcp", running.url()))
            .json(&serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}))
            .send()
            .await
            .unwrap();
        assert_eq!(mcp.status(), 401);
        running.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn a_second_studio_on_the_same_data_dir_is_refused() {
        let data = std::env::temp_dir().join(format!("studio-twice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let opts = Options {
            port: 0,
            data: data.clone(),
            audio: transport::AudioMode::Silent,
            ..Default::default()
        };
        let first = start(&opts).await.unwrap();
        let e = start(&opts).await.err().expect("refused").to_string();
        assert!(e.contains("another nervess studio"), "{e}");
        assert!(
            e.contains(&first.addr.to_string()),
            "names the one in the way: {e}"
        );
        first.shutdown().await.unwrap();
        start(&opts).await.unwrap().shutdown().await.unwrap();
    }

    #[test]
    fn reloading_says_what_waits_for_a_restart() {
        let running = config::Config::parse("port = 1\n[log]\nlevel = \"info\"").unwrap();
        let same = running.clone();
        // The level may not apply (no logger installed in tests); the notes say so.
        let notes = reload_config(&running, &same);
        assert!(!notes.iter().any(|n| n.contains("next start")), "{notes:?}");
        let moved = config::Config::parse("port = 2\n[log]\nlevel = \"debug\"").unwrap();
        let notes = reload_config(&running, &moved);
        assert!(notes.iter().any(|n| n.contains("next start")), "{notes:?}");
        let bad = config::Config::parse("[log]\nlevel = \"loud\"").unwrap();
        let notes = reload_config(&running, &bad);
        assert!(notes.iter().any(|n| n.contains("log.level")), "{notes:?}");
    }

    fn silent(name: &str, port: u16) -> Options {
        let data = std::env::temp_dir().join(format!("studio-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        Options {
            port,
            data,
            audio: transport::AudioMode::Silent,
            ..Default::default()
        }
    }

    /// A port nothing listens on right now (never the default one: tests do not bind that).
    fn free_port() -> u16 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    }

    #[test]
    fn the_desktop_port_is_fixed_unless_it_is_left_to_chance() {
        assert_eq!(desktop_port(None, None), (7340, true));
        assert_eq!(desktop_port(Some(7400), None), (7400, false));
        assert_eq!(desktop_port(None, Some(7401)), (7401, false));
        assert_eq!(
            desktop_port(Some(7400), Some(7401)),
            (7400, false),
            "flag wins"
        );
        assert_eq!(desktop_port(Some(0), None), (0, false));
    }

    #[tokio::test]
    async fn a_free_port_is_taken_as_asked() {
        let port = free_port();
        let opts = Options {
            port_fallback: true,
            ..silent("port-free", port)
        };
        let running = start(&opts).await.unwrap();
        assert_eq!(running.addr.port(), port);
        let lock = std::fs::read_to_string(opts.data.join(datalock::FILE)).unwrap();
        assert!(lock.contains(&format!("http://127.0.0.1:{port}")), "{lock}");
        running.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn a_taken_port_falls_back_only_when_allowed() {
        let squatter = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = squatter.local_addr().unwrap().port();
        let strict = silent("port-strict", port);
        let e = start(&strict).await.err().expect("refused").to_string();
        assert!(e.contains(&port.to_string()) && e.contains("in use"), "{e}");
        let opts = Options {
            port_fallback: true,
            ..strict
        };
        let running = start(&opts).await.unwrap();
        assert_ne!(running.addr.port(), port);
        // Where it went is where the lock file says to look.
        let h = datalock::holder(&opts.data).expect("held");
        assert_eq!(h.url, Some(running.url()));
        running.shutdown().await.unwrap();
    }
}
