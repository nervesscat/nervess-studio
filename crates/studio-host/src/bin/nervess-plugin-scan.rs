//! The plugin scanner: describes one plugin file in its own process, so a plugin that crashes
//! while loading takes down this process and not the studio. See `studio_host::scanner`.

fn main() {
    studio_host::scanner::serve_scans();
    eprintln!(
        "nervess-plugin-scan: run by the studio as `{} <clap|vst3> <plugin path>`",
        studio_host::scanner::SCANNER_ARG
    );
    std::process::exit(2);
}
