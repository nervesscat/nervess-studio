//! The registry lists each effect once: a second entry shows the device twice in every browser.

#[test]
fn every_kind_is_registered_once() {
    let mut seen = std::collections::HashSet::new();
    for (info, _) in studio_fx::REGISTRY {
        assert!(seen.insert(info.kind), "{} is registered twice", info.kind);
    }
}
