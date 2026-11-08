//! A panic on a plugin host's thread lands in the dev error log as a host record, linked to the
//! action-log entry before it.

#[test]
fn a_panic_on_a_plugin_thread_is_recorded_with_its_action_seq() {
    let dir = std::env::temp_dir().join(format!("host-errlog-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("errors.jsonl");
    studio_errors::open(&path).unwrap();
    studio_errors::install_panic_hook();
    studio_errors::note_action(34);
    let h = std::thread::Builder::new()
        .name("plugin-host-fake".into())
        .spawn(|| panic!("fake plugin crashed"))
        .unwrap();
    assert!(h.join().is_err());
    let recs = studio_errors::file::read_all(&path).unwrap();
    let rec = recs
        .iter()
        .find(|r| r.message == "fake plugin crashed")
        .expect("a panic record");
    assert_eq!(rec.level, studio_errors::Level::Panic);
    assert_eq!(rec.source, studio_errors::Source::Host);
    assert_eq!(rec.action_seq, Some(34));
    let _ = std::fs::remove_dir_all(&dir);
}
