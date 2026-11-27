//! What the binary says about itself: `--help`, `--version` and `--print-config` (the options
//! in effect, as a config file).

use crate::transport::AudioMode;
use crate::Options;

/// `nervess-studio --help`.
pub const HELP: &str = "\
nervess-studio: the studio server (HTTP API, live updates, MCP for agents)

USAGE:
    nervess-studio [OPTIONS] [PROJECT.nervess]

OPTIONS:
    --config <file>          Read this config file (default: the platform's config dir;
                             NERVESS_STUDIO_CONFIG also names one). Flags override it.
    --port <n>               Port to listen on (default 7340; 0 picks a free one)
    --bind <ip>              Address to listen on (default 127.0.0.1; others need --token)
    --token <secret>         Auth token every request must carry (NERVESS_STUDIO_TOKEN)
    --token-file <file>      Read the auth token from this file (kept out of the process list)
    --allow-origin <origin>  Let this browser origin call the API (repeatable)
    --max-body-mb <n>        Largest request body accepted (default 64)
    --data <dir>             Where the action log, autosaves, samples and bounces live
    --project <file>         Open this project
    --ui <dir>               Serve the built UI from this folder
    --stdio                  Serve MCP on stdin/stdout instead of HTTP; when a studio runs in
                             the data dir (the desktop app), relay to it instead
    --no-audio               Play on a silent clock (NERVESS_STUDIO_NO_AUDIO=1)
    --audio-host <name>      Audio API: alsa or jack (PipeWire's JACK); default: alsa
    --audio-device <name>    Output device by name (default: the system's)
    --buffer-size <frames>   Audio buffer size (default: the profile's, 256 or 1024 in Draft)
    --sample-rate <hz>       Sample rate (default: the device's)
    --plugin-path <dir>      Look for CLAP/VST3 plugins here first (repeatable)
    --autosave <secs>        Autosave unsaved changes this often (default 60; 0 turns it off)
    --no-autosave            Do not autosave (still autosaves when stopping)
    --log-level <level>      error, warn, info (default), debug or trace; RUST_LOG overrides
    --log-dir <dir>          Where the daily log files go (default: logs in the data dir)
    --log-keep-days <n>      Daily log files kept (default 14)
    --print-config           Print the options in effect as a config file and exit
    --write-config           Write them to the config file (if there is none yet) and exit
    -h, --help               Print this and exit
    -V, --version            Print the version and exit
";

/// `nervess-studio --version`.
pub fn version() -> String {
    format!("nervess-studio {}", env!("CARGO_PKG_VERSION"))
}

/// What the binary does instead of serving, from its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Info {
    Help,
    Version,
    PrintConfig,
    WriteConfig,
}

/// `--help`, `--version` or `--print-config`, if asked for.
pub fn info_flag(args: &[String]) -> Option<Info> {
    args.iter().find_map(|a| match a.as_str() {
        "-h" | "--help" => Some(Info::Help),
        "-V" | "--version" => Some(Info::Version),
        "--print-config" => Some(Info::PrintConfig),
        "--write-config" => Some(Info::WriteConfig),
        _ => None,
    })
}

fn quote(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

fn path(p: &std::path::Path) -> String {
    quote(&p.to_string_lossy())
}

/// Writes the options in effect to `path` as a config file, unless one is there (never
/// overwritten). The token is left out; a token file is kept by name.
pub fn write_config(o: &Options, path: &std::path::Path) -> anyhow::Result<()> {
    if path.exists() {
        anyhow::bail!(
            "{} already exists; edit it, or see the options in effect with --print-config",
            path.display()
        );
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = format!(
        "# nervess-studio config (see `nervess-studio --help`); flags override what is here.\n{}",
        config_toml(o)
    );
    std::fs::write(path, text)?;
    Ok(())
}

/// The options in effect as a config file the studio reads back; the token is not printed.
pub fn config_toml(o: &Options) -> String {
    let mut out = String::new();
    let mut line = |s: String| {
        out.push_str(&s);
        out.push('\n');
    };
    line(format!("port = {}", o.port));
    line(format!("bind = {}", quote(&o.bind.to_string())));
    line(format!("data_dir = {}", path(&o.data)));
    if o.auth_token.is_some() {
        line("# auth_token is set (not shown)".into());
    }
    let origins: Vec<String> = o.allowed_origins.iter().map(|s| quote(s)).collect();
    line(format!("allowed_origins = [{}]", origins.join(", ")));
    line(format!("max_body_mb = {}", o.max_body_mb));
    line(String::new());
    line("[audio]".into());
    line(format!("enabled = {}", o.audio == AudioMode::Auto));
    match &o.audio_host {
        Some(h) => line(format!("host = {}", quote(h))),
        None => line("# host: the platform's default".into()),
    }
    match &o.audio_device {
        Some(d) => line(format!("device = {}", quote(d))),
        None => line("# device: the system's default".into()),
    }
    match o.buffer_size {
        Some(n) => line(format!("buffer_size = {n}")),
        None => line("# buffer_size: the profile's (256, or 1024 in Draft)".into()),
    }
    match o.sample_rate {
        Some(n) => line(format!("sample_rate = {n}")),
        None => line("# sample_rate: the device's default".into()),
    }
    line(String::new());
    line("[plugins]".into());
    let paths: Vec<String> = o.plugin_paths.iter().map(|p| path(p)).collect();
    line(format!("paths = [{}]", paths.join(", ")));
    line(String::new());
    line("[autosave]".into());
    line(format!("enabled = {}", o.autosave_secs > 0));
    if o.autosave_secs > 0 {
        line(format!("interval_secs = {}", o.autosave_secs));
    }
    line(String::new());
    line("[log]".into());
    line(format!("level = {}", quote(&o.log_level)));
    line(format!("dir = {}", path(&o.log_dir())));
    line(format!("keep_days = {}", o.log_keep_days));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::path::PathBuf;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn info_flags() {
        assert_eq!(info_flag(&args(&["--port", "1", "-h"])), Some(Info::Help));
        assert_eq!(info_flag(&args(&["--version"])), Some(Info::Version));
        assert_eq!(
            info_flag(&args(&["--print-config"])),
            Some(Info::PrintConfig)
        );
        assert_eq!(info_flag(&args(&["--port", "1"])), None);
        assert!(version().starts_with("nervess-studio "));
        // Every flag the options read is in the help.
        for flag in [
            "--bind",
            "--token",
            "--buffer-size",
            "--audio-host",
            "--sample-rate",
            "--plugin-path",
            "--log-dir",
        ] {
            assert!(HELP.contains(flag), "{flag}");
        }
    }

    #[test]
    fn printed_config_reads_back_the_same() {
        let o = Options {
            port: 9000,
            bind: "0.0.0.0".parse().unwrap(),
            data: PathBuf::from("/srv/studio \"x\""),
            auth_token: Some("hidden".into()),
            allowed_origins: vec!["https://a.example".into()],
            audio_device: Some("USB Audio".into()),
            buffer_size: Some(128),
            audio_host: Some("jack".into()),
            sample_rate: Some(96_000),
            plugin_paths: vec![PathBuf::from("/opt/plugins")],
            autosave_secs: 30,
            log_level: "debug".into(),
            log_keep_days: 30,
            ..Options::default()
        };
        let text = config_toml(&o);
        assert!(!text.contains("hidden"), "{text}");
        let c = Config::parse(&text).unwrap();
        let mut back = Options {
            auth_token: Some("hidden".into()),
            ..Options::default()
        };
        back.apply_config(&c);
        assert_eq!(back.port, 9000);
        assert_eq!(back.bind, o.bind);
        assert_eq!(back.data, o.data);
        assert_eq!(back.allowed_origins, o.allowed_origins);
        assert_eq!(back.audio_device, o.audio_device);
        assert_eq!(back.buffer_size, Some(128));
        assert_eq!(back.audio_host.as_deref(), Some("jack"));
        assert_eq!(back.sample_rate, Some(96_000));
        assert_eq!(back.plugin_paths, o.plugin_paths);
        assert_eq!(back.autosave_secs, 30);
        assert_eq!(back.log_level, "debug");
        assert_eq!(back.log_keep_days, 30);
        let off = Options {
            autosave_secs: 0,
            audio: AudioMode::Silent,
            ..Options::default()
        };
        let c = Config::parse(&config_toml(&off)).unwrap();
        assert_eq!(c.autosave.enabled, Some(false));
        assert_eq!(c.audio.enabled, Some(false));
    }

    #[test]
    fn the_token_can_come_from_a_file() {
        let dir = std::env::temp_dir().join(format!("studio-tokfile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tok = dir.join("token");
        std::fs::write(&tok, "  s3cret  \nignored\n").unwrap();
        let cfg = dir.join("config.toml");
        std::fs::write(
            &cfg,
            format!("auth_token_file = {}", quote(&tok.to_string_lossy())),
        )
        .unwrap();
        let o = Options::load(args(&["--config", &cfg.to_string_lossy()])).unwrap();
        assert_eq!(o.auth_token.as_deref(), Some("s3cret"));
        std::fs::write(&cfg, "").unwrap();
        let flag = args(&[
            "--config",
            &cfg.to_string_lossy(),
            "--token-file",
            &tok.to_string_lossy(),
        ]);
        assert_eq!(
            Options::load(flag).unwrap().auth_token.as_deref(),
            Some("s3cret")
        );
        std::fs::write(&tok, "\n").unwrap();
        let flag = args(&[
            "--config",
            &cfg.to_string_lossy(),
            "--token-file",
            &tok.to_string_lossy(),
        ]);
        assert!(Options::load(flag)
            .unwrap_err()
            .to_string()
            .contains("empty"));
        let missing = args(&[
            "--config",
            &cfg.to_string_lossy(),
            "--token-file",
            "/no/such/token",
        ]);
        assert!(Options::load(missing).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_flags_are_errors() {
        let empty = std::env::temp_dir().join(format!("studio-empty-{}.toml", std::process::id()));
        std::fs::write(&empty, "").unwrap();
        let cfg = empty.display().to_string();
        let load = |a: &[&str]| Options::load(args(&["--config", &cfg]).into_iter().chain(args(a)));
        assert!(load(&["--port", "x"])
            .unwrap_err()
            .to_string()
            .contains("--port"));
        assert!(load(&["--bogus"])
            .unwrap_err()
            .to_string()
            .contains("--bogus"));
        assert!(load(&["--log-level", "loud"]).is_err());
        assert!(load(&["--buffer-size", "0"]).is_err());
        assert!(load(&["--sample-rate", "12"]).is_err());
        let o = load(&["--audio-host", "jack", "--sample-rate", "44100"]).unwrap();
        assert_eq!(o.audio_host.as_deref(), Some("jack"));
        assert_eq!(o.sample_rate, Some(44_100));
        assert!(load(&["--port"])
            .unwrap_err()
            .to_string()
            .contains("needs a value"));
        let o = load(&["song.nervess", "--port", "1"]).unwrap();
        assert_eq!(o.project, Some(PathBuf::from("song.nervess")));
        assert_eq!(o.port, 1);
    }

    #[test]
    fn writes_a_config_once() {
        let dir = std::env::temp_dir().join(format!("studio-writecfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("sub").join("config.toml");
        let o = Options {
            port: 9001,
            ..Options::default()
        };
        write_config(&o, &file).unwrap();
        let c = Config::load(&file, true).unwrap();
        assert_eq!(c.port, Some(9001));
        assert!(write_config(&o, &file)
            .unwrap_err()
            .to_string()
            .contains("already exists"));
        assert_eq!(
            info_flag(&args(&["--write-config"])),
            Some(Info::WriteConfig)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
