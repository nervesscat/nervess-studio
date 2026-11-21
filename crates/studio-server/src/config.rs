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
//! auth_token_file = "~/.config/nervess-studio/token"   # or: the token in a file of its own
//! allowed_origins = ["https://studio.example.com"]
//! max_body_mb = 256
//!
//! [audio]
//! enabled = true              # false: play on a silent clock
//! host = "jack"               # alsa or jack (PipeWire's JACK: lowest latency); default: alsa
//! device = "USB Audio"        # an output device by name; default: the system's
//! buffer_size = 256           # frames; default: the profile's (256, or 1024 in Draft)
//! sample_rate = 48000         # Hz; default: the device's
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

/// Sample rates the studio accepts asking for, in Hz.
pub const RATE_RANGE: std::ops::RangeInclusive<u32> = 8_000..=384_000;

/// The parsed file. `None` is "not set": the default (or the flag) applies.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub port: Option<u16>,
    pub bind: Option<IpAddr>,
    pub data_dir: Option<PathBuf>,
    pub auth_token: Option<String>,
    /// A file holding the token (its first line), so it is in neither the config nor argv.
    pub auth_token_file: Option<PathBuf>,
    pub allowed_origins: Option<Vec<String>>,
    pub max_body_mb: Option<u64>,
    pub audio: AudioConfig,
    pub performance: PerformanceConfig,
    pub plugins: PluginsConfig,
    pub autosave: AutosaveConfig,
    pub log: LogConfig,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AudioConfig {
    pub enabled: Option<bool>,
    pub host: Option<String>,
    pub device: Option<String>,
    pub buffer_size: Option<u32>,
    pub sample_rate: Option<u32>,
}

/// `[performance]`: the live path's profile (`draft`, `balanced`, `quality` or `precise`), chosen
/// per user and set from the status bar. Absent is `balanced`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PerformanceConfig {
    pub profile: Option<String>,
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
    /// Daily log files kept.
    pub keep_days: Option<usize>,
}

impl Config {
    /// Parses a config file's text; `~/` in paths is the home dir.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let mut c: Self = toml::from_str(text)?;
        c.data_dir = c.data_dir.map(|p| expand_home(&p));
        c.plugins.paths = c.plugins.paths.iter().map(|p| expand_home(p)).collect();
        c.log.dir = c.log.dir.map(|p| expand_home(&p));
        c.auth_token_file = c.auth_token_file.map(|p| expand_home(&p));
        if c.audio.buffer_size == Some(0) {
            anyhow::bail!("audio.buffer_size must be at least 1 frame");
        }
        if let Some(name) = &c.performance.profile {
            if studio_engine::profile::Profile::parse(name).is_none() {
                anyhow::bail!("performance.profile must be draft, balanced, quality or precise");
            }
        }
        if let Some(r) = c.audio.sample_rate.filter(|r| !RATE_RANGE.contains(r)) {
            anyhow::bail!("audio.sample_rate {r} is outside 8000-384000 Hz");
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

static ACTIVE: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// Sets the file settings changed while running are written to (the one read at start, or
/// the default path).
pub fn set_active_file(path: PathBuf) {
    *ACTIVE.write().unwrap_or_else(|e| e.into_inner()) = Some(path);
}

/// The file settings changed while running are written to.
pub fn active_file() -> PathBuf {
    ACTIVE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(default_config_path)
}

/// Sets (`Some`) or removes (`None`) `key` in `[table]` of the config file at `path`, keeping
/// everything else in it as written (comments, order), creating the file and its folder when
/// missing. Refuses (and changes nothing) when the result would not load.
pub fn write_keys(
    path: &Path,
    table: &str,
    keys: &[(&str, Option<toml_edit::Value>)],
) -> anyhow::Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(anyhow::anyhow!("config {}: {e}", path.display())),
    };
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e| anyhow::anyhow!("config {}: {e}", path.display()))?;
    let t = doc
        .entry(table)
        .or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()))
        .as_table_mut()
        .ok_or_else(|| anyhow::anyhow!("config {}: {table} is not a table", path.display()))?;
    for (k, v) in keys {
        match v {
            Some(v) => {
                t.insert(k, toml_edit::Item::Value(v.clone()));
            }
            None => {
                t.remove(k);
            }
        }
    }
    let out = doc.to_string();
    Config::parse(&out)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, out)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Writes the output device (`None`: the default) and buffer size (`None`: the device's) to
/// `[audio]` in the config file, so the next start opens the same output.
pub fn remember_audio(
    path: &Path,
    device: Option<&str>,
    buffer_size: Option<u32>,
) -> anyhow::Result<()> {
    write_keys(
        path,
        "audio",
        &[
            ("device", device.map(toml_edit::Value::from)),
            (
                "buffer_size",
                buffer_size.map(|n| toml_edit::Value::from(i64::from(n))),
            ),
        ],
    )
}

/// Writes the live path's performance profile to `[performance]`.
pub fn remember_profile(path: &Path, profile: &str) -> anyhow::Result<()> {
    write_keys(
        path,
        "performance",
        &[("profile", Some(toml_edit::Value::from(profile)))],
    )
}

/// Writes the audio API and sample rate (`None`: removed, the defaults) into `[audio]`.
pub fn remember_backend(
    path: &Path,
    host: Option<&str>,
    sample_rate: Option<u32>,
) -> anyhow::Result<()> {
    write_keys(
        path,
        "audio",
        &[
            ("host", host.map(toml_edit::Value::from)),
            (
                "sample_rate",
                sample_rate.map(|n| toml_edit::Value::from(i64::from(n))),
            ),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_host_and_rate_parse_and_are_checked() {
        let c = Config::parse("[audio]\nhost = \"jack\"\nsample_rate = 96000").unwrap();
        assert_eq!(c.audio.host.as_deref(), Some("jack"));
        assert_eq!(c.audio.sample_rate, Some(96_000));
        assert!(Config::parse("[audio]\nsample_rate = 100").is_err());
        assert!(Config::parse("[audio]\nsample_rate = 1000000").is_err());
    }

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

    #[test]
    fn remembering_the_audio_output_keeps_the_rest_of_the_file() {
        let dir = std::env::temp_dir().join(format!("studio-remember-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("nested").join("config.toml");
        remember_audio(&file, Some("USB Audio"), Some(256)).unwrap();
        let c = Config::load(&file, true).unwrap();
        assert_eq!(c.audio.device.as_deref(), Some("USB Audio"));
        assert_eq!(c.audio.buffer_size, Some(256));

        std::fs::write(
            &file,
            "# my studio\nport = 9000 # fixed\n\n[audio]\nenabled = true\ndevice = \"Old\"\n",
        )
        .unwrap();
        remember_audio(&file, None, Some(128)).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            text.contains("# my studio") && text.contains("port = 9000 # fixed"),
            "{text}"
        );
        let c = Config::parse(&text).unwrap();
        assert_eq!(c.audio.device, None, "back to the default");
        assert_eq!(c.audio.buffer_size, Some(128));
        assert_eq!(c.audio.enabled, Some(true));

        // A file that does not parse is left alone.
        std::fs::write(&file, "port = [").unwrap();
        assert!(remember_audio(&file, None, None).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "port = [");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_profile_is_saved_under_performance() {
        let dir =
            std::env::temp_dir().join(format!("studio-config-profile-{}", std::process::id()));
        let file = dir.join("config.toml");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, "# mine\nport = 7400\n").unwrap();
        remember_profile(&file, "draft").unwrap();
        let c = Config::load(&file, true).unwrap();
        assert_eq!(c.performance.profile.as_deref(), Some("draft"));
        assert_eq!(c.port, Some(7400));
        assert!(std::fs::read_to_string(&file).unwrap().contains("# mine"));
        assert!(Config::parse("[performance]\nprofile = \"loud\"\n").is_err());
    }
}
