//! The plugin host: runs one plugin for the studio in a process of its own, so a plugin that
//! crashes takes down this process and not the studio. See `studio_host::sandbox`.

fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == studio_host::sandbox::HOST_ARG)
    {
        std::process::exit(studio_host::sandbox::child::main());
    }
    eprintln!(
        "nervess-plugin-host: run by the studio as `{}`",
        studio_host::sandbox::HOST_ARG
    );
    std::process::exit(2);
}
