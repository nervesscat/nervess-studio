//! The command line: `nervess-studio-desktop [project.nervess]`. File managers launch the app
//! with the project path (file associations), and a second launch passes its arguments to the
//! running instance with the directory it was started in.

use std::path::{Path, PathBuf};

/// `nervess-studio-desktop --help`.
pub const USAGE: &str = "\
nervess-studio-desktop: the nervess studio app

Usage: nervess-studio-desktop [project.nervess | --new]

  project.nervess   open this project (in the running window, if the app is already open)
  --new             start a new project (in the running window: it asks about unsaved changes)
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

/// `--new`: a new project (the launcher's "New Project" action).
pub fn wants_new(args: &[String]) -> bool {
    args.iter().any(|a| a == "--new")
}

/// The project file named on the command line: the first argument that is not a flag, resolved
/// against `cwd` when relative. `file://` URLs (some launchers pass those) become paths.
pub fn project_arg(args: impl IntoIterator<Item = String>, cwd: &Path) -> Option<PathBuf> {
    args.into_iter()
        .filter(|a| !a.is_empty() && !a.starts_with('-'))
        .map(|a| {
            let url = a
                .starts_with("file:")
                .then(|| tauri::Url::parse(&a).ok())
                .flatten();
            url.and_then(|u| u.to_file_path().ok())
                .unwrap_or_else(|| PathBuf::from(a))
        })
        .map(|p| if p.is_absolute() { p } else { cwd.join(p) })
        .next()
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
