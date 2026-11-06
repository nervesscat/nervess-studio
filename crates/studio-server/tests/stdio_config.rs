//! MCP over stdio starts with the same process-wide settings as the HTTP server (its own
//! process: those settings are process-wide).

use std::path::PathBuf;
use studio_server::{run_stdio_until, Options};

#[tokio::test]
async fn stdio_takes_the_plugin_paths_too() {
    let data = std::env::temp_dir().join(format!("studio-stdio-cfg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let opts = Options {
        data: data.clone(),
        stdio: true,
        plugin_paths: vec![PathBuf::from("/stdio/plugins")],
        ..Default::default()
    };
    // Stops at once: only what is set up before serving matters here.
    run_stdio_until(&opts, async {}).await.unwrap();
    let paths = studio_host::scan::search_paths(studio_host::Format::Clap);
    assert_eq!(paths.first(), Some(&PathBuf::from("/stdio/plugins")));
    let _ = std::fs::remove_dir_all(&data);
}
