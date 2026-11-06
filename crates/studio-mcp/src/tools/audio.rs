//! `get_audio_status`: what the human hears through, and whether it is healthy. Agents cannot
//! hear crackles; this says when the output drops out, runs hot or plays late, and what to
//! suggest (a larger buffer, freezing a heavy track, realtime scheduling).

use crate::{Ctx, Tool};
use serde_json::{json, Value};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "get_audio_status",
        description: "The studio's audio output now: the device (or the silent clock and why), sample rate and channels, DSP load (render time over the time the audio covers; 1.0 is the deadline), dropouts (xruns) since it opened, whether it stalled, and when the studio measures them the output latency and whether the audio thread runs realtime. `advice` lists what needs attention in plain words (dropouts: a larger buffer; a hot DSP load: fewer or lighter devices). Use it when the human says it crackles, stutters or plays late. Only available when the MCP server runs inside the studio.",
        input_schema: || json!({ "type": "object", "properties": {} }),
        call: get_audio_status,
    }]
}

fn get_audio_status(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let host = ctx
        .host
        .as_mut()
        .ok_or("no audio output here: this MCP server is not running inside the studio")?;
    let mut v = host.audio_status()?;
    v["advice"] = json!(advice(&v));
    Ok(v)
}

/// What needs attention in a status, in plain words; empty when all is well.
pub fn advice(a: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if a["device"].is_null() {
        out.push(format!(
            "no audio device: the studio plays on a silent clock ({}); the human hears nothing",
            a["fallback"].as_str().unwrap_or("none opened")
        ));
        return out;
    }
    if a["stalled"] == true {
        out.push("the device stopped calling back; the studio is reopening it".into());
    }
    if let Some(n) = a["xruns"].as_u64().filter(|n| *n > 0) {
        out.push(format!(
            "{n} dropout{} since the output opened: a larger buffer size stops them, at the cost \
             of latency",
            if n == 1 { "" } else { "s" }
        ));
    }
    if let Some(load) = a["cpu_load"].as_f64().filter(|l| *l >= 0.8) {
        out.push(format!(
            "the DSP load is {:.0}% of the deadline: dropouts are near; bounce or freeze a heavy \
             track, or use lighter devices",
            load * 100.0
        ));
    }
    if a["realtime"]["realtime"] == false && a["realtime"]["via"] == "none" {
        out.push(
            "the audio thread runs at normal priority, so other programs can make it drop out \
             (nervess doctor says how to fix it)"
                .into(),
        );
    }
    if let Some(ms) = a["output_latency_ms"].as_f64().filter(|ms| *ms > 30.0) {
        out.push(format!(
            "the output plays {ms:.0} ms late: playing live along to it will feel sluggish; a \
             smaller buffer helps"
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_healthy_output_needs_nothing() {
        let a = json!({ "device": "Built-in", "xruns": 0, "cpu_load": 0.2, "stalled": false,
            "output_latency_ms": 10.0, "realtime": { "realtime": true, "via": "rtkit" } });
        assert!(advice(&a).is_empty());
    }

    #[test]
    fn problems_are_spelled_out() {
        let a = json!({ "device": "USB", "xruns": 3, "cpu_load": 0.95, "stalled": true,
            "output_latency_ms": 60.0, "realtime": { "realtime": false, "via": "none" } });
        let adv = advice(&a);
        assert_eq!(adv.len(), 5, "{adv:?}");
        assert!(adv[1].contains("3 dropouts") && adv[2].contains("95%"));
        let silent = json!({ "device": null, "fallback": "no device" });
        assert_eq!(advice(&silent).len(), 1);
        assert!(advice(&silent)[0].contains("silent clock (no device)"));
    }

    #[test]
    fn outside_the_studio_it_says_so() {
        let mut session = studio_core::Session::new(studio_core::Project::default());
        let mut ctx = Ctx::new(
            &mut session,
            studio_core::Actor::agent("test"),
            std::env::temp_dir(),
        );
        let err = get_audio_status(&mut ctx, &json!({})).unwrap_err();
        assert!(err.contains("not running inside the studio"));
    }
}
