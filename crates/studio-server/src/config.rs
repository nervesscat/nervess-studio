//! The studio's config file: `config.toml` in the platform's config dir
//! (`%APPDATA%\nervess-studio` on Windows, else `$XDG_CONFIG_HOME/nervess-studio` or
//! `~/.config/nervess-studio`), or the file `--config` / `NERVESS_STUDIO_CONFIG` names.
//!
//! Every key is optional; command-line flags override the file. A missing default file is no
//! error (everything defaults), a missing named file or an unknown key is.
//!
//! ```toml
//! port = 7340
//! bind = "127.0.0.1"          # an address beyond localhost needs auth_token
//! data_dir = "~/Music/nervess-studio"
//! auth_token = "a long random string"
//! allowed_origins = ["https://studio.example.com"]
//! max_body_mb = 256
//!
//! [audio]
//! enabled = true              # false: play on a silent clock
//! device = "USB Audio"        # an output device by name; default: the system's
//! buffer_size = 256           # frames; default: the device's
//!
//! [plugins]
//! paths = ["~/plugins"]       # looked in before the standard CLAP/VST3 folders
//!
//! [autosave]
//! enabled = true
//! interval_secs = 60
//!
//! [log]
//! level = "info"              # error, warn, info, debug, trace
//! dir = "~/.local/state/nervess-studio/logs"   # default: logs in the data dir
//! ```

use serde::Deserialize;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

/// The parsed file. `None` is "not set": the default (or the flag) applies.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub port: Option<u16>,
    pub bind: Option<IpAddr>,
    pub data_dir: Option<PathBuf>,
    pub auth_token: Option<String>,
    pub allowed_origins: Option<Vec<String>>,
    pub max_body_mb: Option<u64>,
    pub audio: AudioConfig,
    pub plugins: PluginsConfig,
    pub autosave: AutosaveConfig,
    pub log: LogConfig,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AudioConfig {
    pub enabled: Option<bool>,
    pub device: Option<String>,
    pub buffer_size: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PluginsConfig {
    pub paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AutosaveConfig {
    pub enabled: Option<bool>,
    pub interval_secs: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LogConfig {
    pub level: Option<String>,
    pub dir: Option<PathBuf>,
}

impl Config {
    /// Parses a config file's text; `~/` in paths is the home dir.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let mut c: Self = toml::from_str(text)?;
        c.data_dir = c.data_dir.map(|p| expand_home(&p));
        c.plugins.paths = c.plugins.paths.iter().map(|p| expand_home(p)).collect();
        c.log.dir = c.log.dir.map(|p| expand_home(&p));
        if c.audio.buffer_size == Some(0) {
            anyhow::bail!("audio.buffer_size must be at least 1 frame");
        }
        Ok(c)
    }

    /// Reads `path`. With `required` false a missing file is the empty config.
    pub fn load(path: &Path, required: bool) -> anyhow::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                Self::parse(&text).map_err(|e| anyhow::anyhow!("config {}: {e}", path.display()))
            }
            Err(e) if !required && e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(anyhow::anyhow!("config {}: {e}", path.display())),
        }
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// `~` and `~/x` are under the home dir; other paths are kept.
pub fn expand_home(p: &Path) -> PathBuf {
    match p.strip_prefix("~") {
        Ok(rest) => home().map_or_else(|| p.to_path_buf(), |h| h.join(rest)),
        Err(_) => p.to_path_buf(),
    }
}

/// `%APPDATA%\nervess-studio\config.toml` on Windows, else
/// `$XDG_CONFIG_HOME/nervess-studio/config.toml` or `~/.config/nervess-studio/config.toml`.
pub fn default_config_path() -> PathBuf {
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let dir = if cfg!(windows) {
        var("APPDATA").or_else(|| home().map(|h| h.join("AppData").join("Roaming")))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| home().map(|h| h.join(".config")))
    };
    dir.map_or_else(
        || PathBuf::from(".nervess-studio"),
        |d| d.join("nervess-studio"),
    )
    .join("config.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_key() {
        let c = Config::parse(
            r#"
            port = 9000
            bind = "0.0.0.0"
            data_dir = "/srv/studio"
            auth_token = "s3cret"
            allowed_origins = ["https://a.example"]
            max_body_mb = 16
            [audio]
            enabled = false
            device = "USB Audio"
            buffer_size = 128
            [plugins]
            paths = ["/opt/plugins", "~/plugins"]
            [autosave]
            enabled = true
            interval_secs = 30
            [log]
            level = "debug"
            dir = "/var/log/studio"
            "#,
        )
        .unwrap();
        assert_eq!(c.port, Some(9000));
        assert_eq!(c.bind, Some("0.0.0.0".parse().unwrap()));
        assert_eq!(c.data_dir, Some(PathBuf::from("/srv/studio")));
        assert_eq!(c.auth_token.as_deref(), Some("s3cret"));
        assert_eq!(c.max_body_mb, Some(16));
        assert_eq!(c.audio.enabled, Some(false));
        assert_eq!(c.audio.device.as_deref(), Some("USB Audio"));
        assert_eq!(c.audio.buffer_size, Some(128));
        assert_eq!(c.plugins.paths[0], PathBuf::from("/opt/plugins"));
        if let Some(h) = home() {
            assert_eq!(c.plugins.paths[1], h.join("plugins"));
        }
        assert_eq!(c.autosave.interval_secs, Some(30));
        assert_eq!(c.log.level.as_deref(), Some("debug"));
    }

    #[test]
    fn empty_is_all_defaults_and_typos_are_errors() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
        let e = Config::parse("prot = 1").unwrap_err().to_string();
        assert!(e.contains("prot"), "{e}");
        assert!(Config::parse("[audio]\nbuffer_size = 0").is_err());
        assert!(Config::parse("bind = \"not an address\"").is_err());
    }

    #[test]
    fn a_missing_default_file_is_fine_a_missing_named_one_is_not() {
        let p = std::env::temp_dir().join("nervess-no-such-config.toml");
        assert_eq!(Config::load(&p, false).unwrap(), Config::default());
        assert!(Config::load(&p, true).is_err());
        assert!(default_config_path().ends_with("nervess-studio/config.toml"));
    }
}
