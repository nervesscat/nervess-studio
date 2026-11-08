//! How records get made: a `tracing` layer for the studio's own warnings and errors, and a
//! panic hook for panics on any thread.

use crate::{report, Level, Record, Source};
use std::fmt::Debug;
use std::panic::PanicHookInfo;
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::layer::{Context, Layer};

/// The studio's own crates by `tracing` target prefix, and where each one's records belong.
/// Other crates' warnings (dependencies) are not recorded: they are in the stderr log.
pub fn source_for_target(target: &str) -> Option<Source> {
    let name = target.split("::").next().unwrap_or(target);
    let name = name
        .strip_prefix("nervess_studio")
        .map_or(name, |_| "studio_server");
    let rest = name.strip_prefix("studio_")?;
    Some(match rest {
        "server" => Source::Server,
        "engine" => Source::Engine,
        "host" => Source::Host,
        "mcp" => Source::Mcp,
        "files" => Source::Files,
        _ => Source::Other,
    })
}

/// Records warnings and errors from the studio's crates (see [`source_for_target`]).
pub struct ErrorLayer;

impl<S: Subscriber> Layer<S> for ErrorLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let meta = event.metadata();
        let level = if *meta.level() == tracing::Level::ERROR {
            Level::Error
        } else if *meta.level() == tracing::Level::WARN {
            Level::Warn
        } else {
            return;
        };
        let Some(source) = source_for_target(meta.target()) else {
            return;
        };
        let mut visitor = Fields::default();
        event.record(&mut visitor);
        let message = visitor
            .message
            .take()
            .unwrap_or_else(|| meta.name().to_string());
        let mut rec = Record::new(level, source, message).with("target", meta.target());
        if let (Some(file), Some(line)) = (meta.file(), meta.line()) {
            rec = rec.with("at", format!("{file}:{line}"));
        }
        for (key, value) in visitor.fields {
            rec = rec.with(&key, value);
        }
        report(rec);
    }
}

#[derive(Default)]
struct Fields {
    message: Option<String>,
    fields: Vec<(String, String)>,
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = Some(value.to_string());
        } else {
            self.fields
                .push((field.name().to_string(), value.to_string()));
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        let text = format!("{value:?}");
        if field.name() == "message" {
            self.message = Some(text);
        } else {
            self.fields.push((field.name().to_string(), text));
        }
    }
}

/// Records every panic, on any thread, with its backtrace, then runs the hook that was there
/// (the default one still prints to stderr). Safe to call more than once: each call adds one
/// more hook layer, so call it once per process.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report(panic_record(info));
        previous(info);
    }));
}

fn panic_record(info: &PanicHookInfo<'_>) -> Record {
    let payload = info
        .payload()
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".into());
    let location = info.location();
    let file = location.map(|l| l.file().to_string()).unwrap_or_default();
    let thread = std::thread::current();
    let source = source_for_path(&file)
        .or_else(|| source_for_thread(thread.name().unwrap_or("")))
        .unwrap_or(Source::Other);
    let mut rec = Record::new(Level::Panic, source, payload)
        .with("thread", thread.name().unwrap_or("unnamed"));
    if let Some(l) = location {
        rec = rec.with("at", format!("{}:{}", l.file(), l.line()));
    }
    rec.with_backtrace(std::backtrace::Backtrace::force_capture().to_string())
}

/// The crate a source file belongs to (the path as the compiler saw it); none for a crate that
/// has no source of its own here, so the thread decides.
fn source_for_path(file: &str) -> Option<Source> {
    let krate = file.split(['/', '\\']).find(|p| p.starts_with("studio-"))?;
    Some(match krate {
        "studio-server" | "studio-cli" => Source::Server,
        "studio-engine" | "studio-synths" | "studio-fx" | "studio-dsp" => Source::Engine,
        "studio-io" => Source::AudioThread,
        "studio-host" => Source::Host,
        "studio-mcp" => Source::Mcp,
        "studio-files" => Source::Files,
        _ => return None,
    })
}

/// For a panic whose file says nothing (a closure in a dependency): the thread's name.
fn source_for_thread(name: &str) -> Option<Source> {
    let n = name.to_ascii_lowercase();
    if n.contains("audio") {
        Some(Source::AudioThread)
    } else if n.contains("plugin") || n.contains("host") {
        Some(Source::Host)
    } else if n.contains("engine") {
        Some(Source::Engine)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_lock;
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn targets_map_to_sources() {
        assert_eq!(
            source_for_target("studio_engine::realtime"),
            Some(Source::Engine)
        );
        assert_eq!(source_for_target("nervess_studio"), Some(Source::Server));
        assert_eq!(
            source_for_target("studio_core::session"),
            Some(Source::Other)
        );
        assert_eq!(source_for_target("hyper::client"), None);
        assert_eq!(
            source_for_path("/w/crates/studio-host/src/x.rs"),
            Some(Source::Host)
        );
    }

    #[test]
    fn warnings_from_the_studio_are_recorded_and_others_are_not() {
        let _g = test_lock();
        let dir = std::env::temp_dir().join(format!("errlayer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("errors.jsonl");
        crate::open(&path).unwrap();
        let sub = tracing_subscriber::Registry::default().with(ErrorLayer);
        tracing::subscriber::with_default(sub, || {
            tracing::warn!(target: "studio_engine::realtime", device = "synth.bass", "xrun");
            tracing::info!(target: "studio_engine", "fine");
            tracing::warn!(target: "hyper::client", "not ours");
        });
        let recs = crate::file::read_all(&path).unwrap();
        assert_eq!(recs.len(), 1, "{recs:?}");
        assert_eq!(recs[0].source, Source::Engine);
        assert_eq!(recs[0].message, "xrun");
        assert_eq!(recs[0].context["device"], "synth.bass");
        crate::close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_panic_on_any_thread_is_recorded_with_its_backtrace() {
        let _g = test_lock();
        let dir = std::env::temp_dir().join(format!("errpanic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("errors.jsonl");
        crate::open(&path).unwrap();
        crate::note_action(7);
        let previous = std::panic::take_hook();
        install_panic_hook();
        let h = std::thread::Builder::new()
            .name("plugin-scan".into())
            .spawn(|| panic!("plugin exploded"))
            .unwrap();
        assert!(h.join().is_err());
        // Restore the hook the test harness had, so other tests keep their output.
        let _ = std::panic::take_hook();
        std::panic::set_hook(previous);
        let recs = crate::file::read_all(&path).unwrap();
        let rec = recs
            .iter()
            .find(|r| r.level == Level::Panic)
            .expect("a panic record");
        assert_eq!(rec.message, "plugin exploded");
        assert_eq!(rec.source, Source::Host);
        assert_eq!(rec.action_seq, Some(7));
        assert!(rec.backtrace.is_some());
        crate::close();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
