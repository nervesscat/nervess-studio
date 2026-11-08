//! Plugin delay compensation as an agent sees it: which devices add latency, and how far the
//! mix trails the transport.

use crate::{Ctx, Tool};
use serde_json::{json, Value};

const SAMPLE_RATE: u32 = 48_000;

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "get_latency",
        description: "Delay compensation at a glance (at 48 kHz): for each track the latency at its input and output and what its own devices add (frames and ms), when everything reaches the master, and how far the mix trails the transport (`output`). Every path is lined up automatically, including groups, sends, returns and sidechains, and bounces start on the beat; use this to find the device that makes playing live feel late. Loads the project's devices like a render does.",
        input_schema: || json!({ "type": "object", "properties": {} }),
        call: get_latency,
    }]
}

fn ms(frames: usize) -> f64 {
    (frames as f64 * 1000.0 / SAMPLE_RATE as f64 * 100.0).round() / 100.0
}

fn get_latency(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let rep = studio_engine::latency::report(p, SAMPLE_RATE);
    let tracks: Vec<Value> = rep
        .tracks
        .iter()
        .map(|t| {
            json!({
                "id": t.track,
                "name": p.track(t.track).map(|x| x.name.as_str()),
                "input_frames": t.input,
                "output_frames": t.output,
                "own_frames": t.own,
                "own_ms": ms(t.own),
            })
        })
        .collect();
    let slowest = rep
        .tracks
        .iter()
        .filter(|t| t.own > 0)
        .max_by_key(|t| t.own)
        .and_then(|t| p.track(t.track))
        .map(|t| t.name.clone());
    Ok(json!({
        "sample_rate": SAMPLE_RATE,
        "tracks": tracks,
        "master_input_frames": rep.master_input,
        "output_frames": rep.output,
        "output_ms": ms(rep.output),
        "slowest_track": slowest,
    }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn get_latency_names_the_track_with_the_lookahead() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Drums", "instrument": "basic" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic" }),
        );
        let v = s.ok("get_latency", json!({}));
        assert_eq!(v["output_frames"], 0);
        assert_eq!(v["slowest_track"], json!(null));
        s.ok(
            "add_effect",
            json!({ "track": "Drums", "effect": "fx.limiter" }),
        );
        let v = s.ok("get_latency", json!({}));
        assert_eq!(v["slowest_track"], "Drums");
        assert!(v["output_frames"].as_u64().unwrap() > 0);
        assert_eq!(v["tracks"][1]["own_frames"], 0);
    }
}
