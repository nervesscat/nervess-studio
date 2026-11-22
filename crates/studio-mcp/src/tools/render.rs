//! Rendering, so agents can check what they made without ears.

use crate::notation::{beats_per_bar, round};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Project, Source};
use studio_engine::analysis::rms_envelope;

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "render_and_analyze",
        description: "Render the project (or a range) offline and measure it: peak and RMS in dB, clipped samples, stereo correlation, integrated loudness (LUFS), and the RMS envelope (per 100 ms by default; `envelope` \"1s\", \"bar\" or \"none\" for less). For per-track levels and frequency balance use analyze_mix. Optionally writes a WAV and returns its path. When the project links soundbanks, also `soundbank_credits` (the attribution text to credit) and `missing_soundbanks` (banks this machine lacks, which render silent; see soundbank_status).",
        input_schema: || json!({
            "type": "object",
            "properties": {
                "from_beats": { "type": "number", "description": "Where to start, default 0" },
                "seconds": { "type": "number", "description": "How long; default to the end plus a 2 s tail" },
                "envelope": { "type": "string", "enum": ["100ms", "1s", "bar", "none"], "description": "RMS envelope resolution, default 100ms" },
                "write_wav": { "type": "boolean" }
            }
        }),
        call: render_and_analyze,
    }]
}

/// Sample rate of the analysis renders.
pub const SAMPLE_RATE: u32 = 48_000;

/// The `from_beats` and `seconds` arguments of the rendering tools.
pub fn range(args: &Value) -> Result<(f64, Option<f64>), String> {
    let from = args::f64_or(args, "from_beats", 0.0)?.max(0.0);
    let seconds = args::opt_f64(args, "seconds")?.map(|s| s.clamp(0.1, 600.0));
    Ok((from, seconds))
}

/// Frames in one bar of `p` at the analysis sample rate.
pub fn bar_frames(p: &Project) -> usize {
    (p.beats_to_seconds(beats_per_bar(p.time_signature)) * SAMPLE_RATE as f64).round() as usize
}

fn render_and_analyze(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let (from, seconds) = range(args)?;
    let envelope = args::opt_str(args, "envelope")?.unwrap_or("100ms");
    let window = match envelope {
        "100ms" => None,
        "1s" => Some(SAMPLE_RATE as usize),
        "bar" => Some(bar_frames(ctx.session.project())),
        "none" => Some(0),
        e => {
            return Err(format!(
                "`envelope` is \"100ms\", \"1s\", \"bar\" or \"none\", got {e:?}"
            ))
        }
    };
    let audio = studio_engine::render(ctx.session.project(), SAMPLE_RATE, from, seconds);
    let mut analysis = studio_engine::analysis::analyze(&audio);
    match window {
        Some(0) => analysis.rms_envelope_db.clear(),
        Some(w) => analysis.rms_envelope_db = rms_envelope(&audio, w),
        None => {}
    }
    // Rounded like analyze_mix: dB and LUFS to 0.1, the correlation to 0.01.
    let db = |x: f32| round(x as f64, 1);
    let mut out = json!({
        "seconds": round(analysis.seconds, 2),
        "peak_db": db(analysis.peak_db),
        "rms_db": db(analysis.rms_db),
        "clipped_samples": analysis.clipped_samples,
        "stereo_correlation": round(analysis.stereo_correlation as f64, 2),
        "loudness_lufs": analysis.loudness_lufs.map(db),
    });
    if window != Some(0) {
        out["rms_envelope_db"] = json!(analysis
            .rms_envelope_db
            .iter()
            .map(|&x| db(x))
            .collect::<Vec<_>>());
        out["envelope"] = json!(envelope);
    }
    if args
        .get("write_wav")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let dir = ctx.data_dir.join("renders");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("render-r{}.wav", ctx.session.revision()));
        studio_engine::wav::write(&path, &audio).map_err(|e| e.to_string())?;
        out["wav"] = json!(path);
    }
    // A bank the project uses but this machine lacks renders silent: say so. Banks in use are
    // credited with the licence's attribution, for the release notes.
    if !ctx.session.project().soundbanks.is_empty() {
        let missing = super::soundbanks::missing(ctx);
        if !missing.is_empty() {
            out["missing_soundbanks"] = json!(missing);
        }
        out["soundbank_credits"] = json!(studio_soundbank::credits_text(ctx.session.project()));
    }
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({
            "from_beats": from,
            "seconds": analysis.seconds,
            "project": ctx.session.project().name,
            "tempo_bpm": ctx.session.project().tempo_bpm,
        }),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn envelope_resolutions() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C4 E4 G4 C5" }),
        );
        // 120 bpm, 4/4: a bar is 2 s.
        let args = |e: &str| json!({ "seconds": 4.0, "envelope": e });
        let v = s.ok("render_and_analyze", json!({ "seconds": 4.0 }));
        assert_eq!(v["rms_envelope_db"].as_array().unwrap().len(), 40);
        assert!(v["loudness_lufs"].as_f64().unwrap() > -60.0);
        let v = s.ok("render_and_analyze", args("1s"));
        assert_eq!(v["rms_envelope_db"].as_array().unwrap().len(), 4);
        let v = s.ok("render_and_analyze", args("bar"));
        assert_eq!(v["rms_envelope_db"].as_array().unwrap().len(), 2);
        let v = s.ok("render_and_analyze", args("none"));
        assert!(v.get("rms_envelope_db").is_none());
        let peak = v["peak_db"].as_f64().unwrap();
        assert!(peak > -40.0);
        assert_eq!(peak, (peak * 10.0).round() / 10.0, "rounded to 0.1: {peak}");
        let lufs = v["loudness_lufs"].as_f64().unwrap();
        assert_eq!(lufs, (lufs * 10.0).round() / 10.0, "rounded to 0.1: {lufs}");
        assert!(s.call("render_and_analyze", args("2s")).is_err());
    }
}
