//! The command line: `nervess-studio-desktop [project.nervess]`. File managers launch the app
//! with the project path (file associations), and a second launch passes its arguments to the
//! running instance with the directory it was started in.

use std::path::{Path, PathBuf};

/// `nervess-studio-desktop --help`.
pub const USAGE: &str = "\
nervess-studio-desktop: the nervess studio app

Usage: nervess-studio-desktop [project.nervess | --new] [file.mid | file.wav]...

  project.nervess   open this project (in the running window, if the app is already open)
  file.mid file.wav import MIDI and WAV files into the open project at the playhead
  --new             start a new project (in the running window: it asks about unsaved changes)
  --no-audio        play on a silent clock instead of the audio device
  --data <dir>      keep the action log, autosaves, projects and samples in <dir>
  --port <n>        serve the studio (and MCP, at /mcp) on this port; 0 picks a free one.
                    Default: 7340 when it is free, else a free port (see the lock file in
                    the data folder, studio.lock, for where it is)
  -h, --help        this help
  -V, --version     the version

For the studio without a window (a server, or MCP for an agent), run nervess-studio.
";

/// What the command line asks for before any window: help or the version, printed and done.
pub fn info_flag(args: &[String]) -> Option<String> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        Some(USAGE.to_string())
    } else if args.iter().any(|a| a == "-V" || a == "--version") {
        Some(format!(
            "nervess-studio-desktop {}\n",
            env!("CARGO_PKG_VERSION")
        ))
    } else {
        None
    }
}

/// `--no-audio`: play on the studio's silent clock, without opening the audio device.
pub fn no_audio(args: &[String]) -> bool {
    args.iter().any(|a| a == "--no-audio")
}

/// `--data <dir>`: the folder for the action log, autosaves, projects, samples and the log
/// file instead of the platform's data folder, resolved against `cwd`.
pub fn data_dir(args: &[String], cwd: &Path) -> Option<PathBuf> {
    let i = args.iter().position(|a| a == "--data")?;
    let dir = PathBuf::from(args.get(i + 1)?);
    Some(if dir.is_absolute() {
        dir
    } else {
        cwd.join(dir)
    })
}

/// `--port <n>`: the port the studio listens on. `Ok(None)` without the flag; a flag without a
/// number is an error to show, not to ignore.
pub fn port(args: &[String]) -> Result<Option<u16>, String> {
    let Some(i) = args.iter().position(|a| a == "--port") else {
        return Ok(None);
    };
    let v = args.get(i + 1).map(String::as_str).unwrap_or("");
    v.parse()
        .map(Some)
        .map_err(|_| format!("--port needs a port number (0-65535), not {v:?}"))
}

static DATA: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// The data folder this run uses: `--data`, else the platform's.
pub fn data() -> PathBuf {
    DATA.get_or_init(|| {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let cwd = std::env::current_dir().unwrap_or_default();
        data_dir(&args, &cwd).unwrap_or_else(studio_server::default_data_dir)
    })
    .clone()
}

/// `--new`: a new project (the launcher's "New Project" action).
pub fn wants_new(args: &[String]) -> bool {
    args.iter().any(|a| a == "--new")
}

/// MIDI and WAV files ("Open With" from the file manager): imported into the open project
/// rather than opened as one.
pub fn is_import(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    ["mid", "midi", "smf", "wav", "wave"]
        .iter()
        .any(|x| ext.eq_ignore_ascii_case(x))
}

/// The MIDI and WAV files named on the command line, in order.
pub fn import_args(args: impl IntoIterator<Item = String>, cwd: &Path) -> Vec<PathBuf> {
    paths(args, cwd).filter(|p| is_import(p)).collect()
}

/// The project file named on the command line: the first argument that is not a flag (nor a
/// MIDI or WAV file to import), resolved against `cwd` when relative. `file://` URLs (some
/// launchers pass those) become paths.
pub fn project_arg(args: impl IntoIterator<Item = String>, cwd: &Path) -> Option<PathBuf> {
    paths(args, cwd).find(|p| !is_import(p))
}

fn paths(args: impl IntoIterator<Item = String>, cwd: &Path) -> impl Iterator<Item = PathBuf> {
    let cwd = cwd.to_path_buf();
    let mut after_value = false;
    args.into_iter()
        // `--data <dir>`'s and `--port <n>`'s values are not files to open.
        .filter(move |a| !std::mem::replace(&mut after_value, a == "--data" || a == "--port"))
        .filter(|a| !a.is_empty() && !a.starts_with('-'))
        .map(move |a| {
            let url = a
                .starts_with("file:")
                .then(|| tauri::Url::parse(&a).ok())
                .flatten();
            url.and_then(|u| u.to_file_path().ok())
                .unwrap_or_else(|| PathBuf::from(a))
        })
        .map(move |p| if p.is_absolute() { p } else { cwd.join(p) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn help_and_version_answer_before_any_window() {
        assert!(info_flag(&args(&["--help"])).unwrap().contains("Usage"));
        assert!(info_flag(&args(&["song.nervess", "-V"]))
            .unwrap()
            .starts_with("nervess-studio-desktop "));
        assert_eq!(info_flag(&args(&["song.nervess"])), None);
    }

    #[test]
    fn new_is_a_flag() {
        assert!(wants_new(&args(&["--new"])));
        assert!(!wants_new(&args(&["song.nervess"])));
        assert_eq!(project_arg(args(&["--new"]), Path::new("/")), None);
    }

    #[cfg(unix)]
    #[test]
    fn midi_and_wav_files_are_imported_not_opened() {
        let cwd = Path::new("/music");
        let a = args(&["kick.WAV", "song.nervess", "riff.mid"]);
        assert_eq!(
            import_args(a.clone(), cwd),
            vec![
                PathBuf::from("/music/kick.WAV"),
                PathBuf::from("/music/riff.mid")
            ]
        );
        assert_eq!(
            project_arg(a, cwd),
            Some(PathBuf::from("/music/song.nervess"))
        );
        assert_eq!(project_arg(args(&["kick.wav"]), cwd), None);
    }

    #[cfg(unix)]
    #[test]
    fn data_and_no_audio() {
        let a = args(&["--data", "profile", "--no-audio", "song.nervess"]);
        let cwd = Path::new("/home/me");
        assert_eq!(data_dir(&a, cwd), Some(PathBuf::from("/home/me/profile")));
        assert!(no_audio(&a));
        // The folder after --data is not the project.
        assert_eq!(
            project_arg(a, cwd),
            Some(PathBuf::from("/home/me/song.nervess"))
        );
        assert_eq!(data_dir(&args(&["--data"]), cwd), None);
    }

    #[test]
    fn port_flag() {
        assert_eq!(port(&args(&["song.nervess"])), Ok(None));
        assert_eq!(port(&args(&["--port", "7400"])), Ok(Some(7400)));
        assert_eq!(port(&args(&["--port", "0"])), Ok(Some(0)));
        assert!(port(&args(&["--port"])).is_err());
        assert!(port(&args(&["--port", "http"])).is_err());
        assert!(port(&args(&["--port", "70000"])).is_err());
        // The number is not the project.
        assert_eq!(project_arg(args(&["--port", "7400"]), Path::new("/")), None);
    }

    #[cfg(unix)]
    #[test]
    fn finds_the_project_and_skips_flags() {
        let cwd = Path::new("/home/me/music");
        assert_eq!(project_arg(args(&[]), cwd), None);
        assert_eq!(project_arg(args(&["--verbose"]), cwd), None);
        assert_eq!(
            project_arg(args(&["--x", "song.nervess"]), cwd),
            Some(PathBuf::from("/home/me/music/song.nervess"))
        );
        assert_eq!(
            project_arg(args(&["/tmp/a.nervess", "b.nervess"]), cwd),
            Some(PathBuf::from("/tmp/a.nervess"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn file_urls_become_paths() {
        assert_eq!(
            project_arg(args(&["file:///tmp/my%20song.nervess"]), Path::new("/")),
            Some(PathBuf::from("/tmp/my song.nervess"))
        );
    }

    // Explorer passes the full path of a double-clicked project; a terminal may pass a relative
    // one or a drive-relative URL.
    #[cfg(windows)]
    #[test]
    fn finds_the_project_on_windows() {
        let cwd = Path::new(r"C:\Users\me\Music");
        assert_eq!(
            project_arg(args(&[r"C:\Users\me\My Song.nervess"]), cwd),
            Some(PathBuf::from(r"C:\Users\me\My Song.nervess"))
        );
        assert_eq!(
            project_arg(args(&["--x", "song.nervess"]), cwd),
            Some(PathBuf::from(r"C:\Users\me\Music\song.nervess"))
        );
        assert_eq!(
            project_arg(args(&[r"\\nas\share\a.nervess"]), cwd),
            Some(PathBuf::from(r"\\nas\share\a.nervess"))
        );
    }

    #[cfg(windows)]
    #[test]
    fn file_urls_become_paths_on_windows() {
        assert_eq!(
            project_arg(
                args(&["file:///C:/Music/my%20song.nervess"]),
                Path::new(r"D:\")
            ),
            Some(PathBuf::from(r"C:\Music\my song.nervess"))
        );
    }
}
