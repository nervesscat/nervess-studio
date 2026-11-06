//! The server starts on a free port and answers over a real socket.

#[tokio::test]
async fn server_answers_over_a_socket() {
    let data = std::env::temp_dir().join(format!("studio-e2e-smoke-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let opts = studio_server::Options {
        port: 0,
        data: data.clone(),
        ..Default::default()
    };
    let running = studio_server::start(&opts).await.unwrap();
    let url = format!("http://{}/api/project", running.addr);
    let resp = reqwest::get(&url).await.unwrap();
    assert!(resp.status().is_success(), "{}", resp.status());
    let body: serde_json::Value = resp.json().await.unwrap();
    assert!(body.is_object(), "{body}");
    running.shutdown().await.unwrap();
    let _ = std::fs::remove_dir_all(&data);
}
