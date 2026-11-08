//! Out-of-process hosting against the real `nervess-plugin-host` binary and its test devices:
//! audio and events go through, state and latency come back, and a plugin that crashes or
//! hangs leaves the studio running, reports itself crashed and can be reloaded.

use std::time::{Duration, Instant};
use studio_device::Effect;
use studio_host::live;
use studio_host::sandbox::{self, testdev};
use studio_host::state::STATE_KEY;

fn setup() {
    std::env::set_var(sandbox::HOST_ENV, env!("CARGO_BIN_EXE_nervess-plugin-host"));
    std::env::set_var(testdev::TEST_DEVICES_ENV, "1");
    std::env::set_var(sandbox::BLOCK_TIMEOUT_ENV, "400");
    std::env::set_var(sandbox::HANG_ENV, "0.3");
}

fn gain(tag: u64) -> Box<dyn Effect> {
    setup();
    sandbox::effect(&testdev::GAIN, None, 48_000.0, tag).expect("the host loads the test gain")
}

fn status(tag: u64) -> sandbox::Status {
    sandbox::status()
        .into_iter()
        .find(|s| s.tag == tag)
        .expect("listed")
}

#[test]
fn an_instrument_plays_through_the_host() {
    setup();
    let mut tone = sandbox::instrument(&testdev::TONE, None, 48_000.0, 101).unwrap();
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    tone.render(&mut l, &mut r);
    assert!(l.iter().all(|s| *s == 0.0), "silent with no notes");
    tone.note_on(60, 1.0);
    tone.note_on(64, 1.0);
    tone.set_param("level", 0.25);
    tone.render(&mut l, &mut r);
    assert!(l.iter().chain(&r).all(|s| *s == 0.5), "two notes at 0.25");
    // It adds to what is there, as instruments do, and long blocks go in pieces.
    let (mut l, mut r) = (vec![1.0f32; 5000], vec![1.0f32; 5000]);
    tone.note_off(60);
    tone.render(&mut l, &mut r);
    assert!(l.iter().chain(&r).all(|s| *s == 1.25), "{:?}", &l[..4]);
    let st = status(101);
    assert!(!st.crashed);
    assert_ne!(st.pid, std::process::id(), "runs in another process");
}

#[test]
fn an_effect_processes_and_reports_latency_sidechain_and_state() {
    let mut fx = gain(102);
    assert!(fx.accepts_sidechain());
    fx.set_param("gain", 0.5);
    fx.set_param("latency", 64.0);
    let (mut l, mut r) = (vec![1.0f32; 256], vec![-1.0f32; 256]);
    fx.process(&mut l, &mut r);
    assert!(l.iter().all(|s| *s == 0.5) && r.iter().all(|s| *s == -0.5));
    assert_eq!(fx.latency(), 64);
    assert!((fx.gain_reduction_db() + 6.02).abs() < 0.01);

    let (mut l, mut r) = (vec![1.0f32; 128], vec![1.0f32; 128]);
    fx.process_sidechain(&mut l, &mut r, &[0.25; 128], &[0.5; 128]);
    assert!(l.iter().all(|s| *s == 0.75) && r.iter().all(|s| *s == 1.0));

    fx.set_data(STATE_KEY, "abc");
    assert_eq!(
        fx.take_data(),
        vec![(STATE_KEY.to_string(), "abc+loaded".to_string())]
    );
    // The project's state saving sees it too.
    let states = studio_host::live::take_states();
    assert!(
        states
            .iter()
            .any(|(tag, k, v)| *tag == 102 && k == STATE_KEY && v == "abc+loaded"),
        "{states:?}"
    );
    assert!(studio_host::live::running().iter().any(|r| r.tag == 102));
}

#[test]
fn a_crash_bypasses_the_effect_and_a_reload_brings_it_back() {
    let mut fx = gain(103);
    fx.set_param("gain", 2.0);
    fx.set_data(STATE_KEY, "s1");
    let (mut l, mut r) = (vec![1.0f32; 64], vec![1.0f32; 64]);
    fx.process(&mut l, &mut r);
    assert_eq!(l[0], 2.0);
    let pid = status(103).pid;

    fx.set_param("fault", testdev::FAULT_CRASH);
    let t0 = Instant::now();
    let (mut l, mut r) = (vec![1.0f32; 64], vec![1.0f32; 64]);
    fx.process(&mut l, &mut r);
    assert!(t0.elapsed() < Duration::from_secs(2));
    assert!(
        l.iter().chain(&r).all(|s| *s == 1.0),
        "the dry signal passes"
    );
    // The host's exit is noticed by a reader thread, a moment later on a busy machine.
    let t0 = Instant::now();
    while !status(103).crashed {
        assert!(
            t0.elapsed() < Duration::from_secs(5),
            "never marked crashed"
        );
        fx.process(&mut l, &mut r);
        assert!(l.iter().all(|s| *s == 1.0), "bypassed meanwhile");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(sandbox::crashed(103));

    fx.set_param("fault", testdev::FAULT_NONE);
    assert_eq!(sandbox::reload(103).unwrap(), 1);
    let (mut l, mut r) = (vec![1.0f32; 64], vec![1.0f32; 64]);
    fx.process(&mut l, &mut r);
    assert!(
        l.iter().all(|s| *s == 2.0),
        "parameters come back: {}",
        l[0]
    );
    let st = status(103);
    assert!(!st.crashed);
    assert_ne!(st.pid, pid);
    // The host reports its state on an idle, as well as on request, so whichever asks first
    // gets it: the state is checked as the studio holds it (a full save of every instance; only
    // this test uses the value "s1"), once it has arrived.
    let t0 = Instant::now();
    while !live::save_all().contains(&(STATE_KEY.to_string(), "s1+loaded".to_string())) {
        assert!(t0.elapsed() < Duration::from_secs(5), "so does the state");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_hung_plugin_costs_one_block_and_counts_as_crashed() {
    let mut fx = gain(104);
    fx.set_param("fault", testdev::FAULT_HANG);
    let (mut l, mut r) = (vec![1.0f32; 64], vec![1.0f32; 64]);
    let t0 = Instant::now();
    fx.process(&mut l, &mut r);
    let first = t0.elapsed();
    assert!(
        first >= Duration::from_millis(390),
        "waits out the block timeout"
    );
    assert!(first < Duration::from_secs(3));
    assert!(l.iter().all(|s| *s == 1.0));
    // Later blocks do not wait for a host that is still stuck.
    let t0 = Instant::now();
    for _ in 0..10 {
        fx.process(&mut l, &mut r);
    }
    assert!(t0.elapsed() < Duration::from_millis(300));
    std::thread::sleep(Duration::from_millis(350));
    fx.process(&mut l, &mut r);
    let st = status(104);
    assert!(st.crashed && st.hung, "{st:?}");

    fx.set_param("fault", testdev::FAULT_NONE);
    fx.set_param("gain", 3.0);
    sandbox::reload(104).unwrap();
    fx.process(&mut l, &mut r);
    assert!(l.iter().all(|s| *s == 3.0));
    assert!(!status(104).crashed);
}

#[test]
fn dropping_a_device_ends_its_host() {
    let fx = gain(105);
    let pid = status(105).pid;
    drop(fx);
    // The instance leaves the list once its last reference is gone. Another test's status call
    // may hold one for a moment, so this waits for it rather than asking once.
    let t0 = Instant::now();
    while sandbox::status().iter().any(|s| s.tag == 105) {
        assert!(t0.elapsed() < Duration::from_secs(5), "still listed");
        std::thread::sleep(Duration::from_millis(10));
    }
    #[cfg(target_os = "linux")]
    {
        let t0 = Instant::now();
        while std::path::Path::new(&format!("/proc/{pid}/status")).exists()
            && std::fs::read_to_string(format!("/proc/{pid}/status"))
                .is_ok_and(|s| !s.contains("zombie"))
        {
            assert!(
                t0.elapsed() < Duration::from_secs(5),
                "host {pid} still runs"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let _ = pid;
}

#[test]
fn edits_made_in_the_hosts_editor_reach_the_studio() {
    let mut fx = gain(106);
    // As if the user turned the gain to 2 in the plugin's editor, inside the host.
    fx.set_param("gain", testdev::EDIT_IN_EDITOR);
    let (mut l, mut r) = (vec![1.0f32; 64], vec![1.0f32; 64]);
    fx.process(&mut l, &mut r);
    assert!(l.iter().all(|s| *s == 2.0));
    // The host reports the edit on its next idle; the studio's idle takes it in, and it comes
    // out as edits from in-process plugins do.
    let t0 = Instant::now();
    let mut seen = Vec::new();
    while t0.elapsed() < Duration::from_secs(3) && seen.is_empty() {
        studio_host::live::idle();
        seen = studio_host::live::take_param_edits()
            .into_iter()
            .filter(|e| e.tag == 106)
            .collect();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!((seen[0].param.as_str(), seen[0].value), ("7", 2.0));
    assert!(!status(106).crashed);
}

#[test]
fn chosen_kinds_run_sandboxed_and_the_choice_is_kept() {
    setup();
    let dir = std::env::temp_dir().join(format!("nervess-sandbox-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::env::set_var("NERVESS_STUDIO_PLUGIN_CACHE", dir.join("plugins.json"));
    std::env::remove_var(sandbox::SANDBOX_ENV);
    let kind = "vst3:0123456789ABCDEF0123456789ABCDEF";
    assert!(!sandbox::enabled_for(kind));
    assert_eq!(
        sandbox::set_sandboxed(kind, true).unwrap(),
        vec![kind.to_string()]
    );
    assert!(sandbox::enabled_for(kind));
    assert!(!sandbox::enabled_for("clap:other"), "only the chosen kind");
    assert_eq!(
        sandbox::sandboxed_kinds(),
        vec![kind.to_string()],
        "read back from disk"
    );
    sandbox::set_sandboxed(kind, true).unwrap();
    assert_eq!(sandbox::sandboxed_kinds().len(), 1, "no duplicates");
    assert!(sandbox::set_sandboxed(kind, false).unwrap().is_empty());
    assert!(!sandbox::enabled_for(kind));
    std::fs::remove_dir_all(&dir).unwrap();
}
