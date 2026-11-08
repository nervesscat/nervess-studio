//! The file status says when the unsaved changes were last autosaved.

use studio_core::{Actor, Command, Project, Session, Source, TrackKind};
use studio_server::state::Studio;

#[test]
fn autosaved_at_is_shown_while_there_are_unsaved_changes() {
    let mut s = Studio::new(
        Session::new(Project::default()),
        std::env::temp_dir().join("studio-autosaved-at"),
    );
    assert!(s.file_json()["autosaved_at"].is_null());
    s.session
        .execute(
            &Actor::human(),
            Source::Ui,
            Command::AddTrack {
                name: "Keys".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap();
    let r = s.session.revision();
    s.mark_autosaved(r);
    assert!(s.file_json()["autosaved_at"].as_u64().unwrap() > 1_700_000_000);
    // Saved (or loaded): nothing unsaved, nothing to report.
    s.saved_revision = r;
    assert!(s.file_json()["autosaved_at"].is_null());
    s.load(Project::default(), None, &Actor::human(), Source::Ui);
    assert!(s.autosaved_at.is_none());
}
