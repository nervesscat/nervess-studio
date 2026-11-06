//! The command line: `nervess-studio-desktop [project.nervess]`. File managers launch the app
//! with the project path (file associations), and a second launch passes its arguments to the
//! running instance with the directory it was started in.

use std::path::{Path, PathBuf};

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
