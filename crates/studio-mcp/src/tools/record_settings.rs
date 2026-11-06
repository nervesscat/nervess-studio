//! How the human's recordings are made, as agents set it up: record mode, quantise-on-record,
//! punch in/out, count-in, input monitoring and latency compensation (`studio-io`'s
//! `RecordSettings`, through the studio host).

use crate::{Ctx, Tool};
use serde_json::{json, Map, Value};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "set_record_settings",
        description: "Read or change how live recordings are made (only the fields given change; `{}` reads them). `mode`: \"overdub\" adds to what is there, \"replace\" clears the recorded span first, \"takes\" keeps each pass as a take of the clip (to pick or comp). `quantize`: {grid (beats, 0.25 = 1/16), strength 0..1, ends} or null. `punch`: [in, out] in beats or null (only that span is recorded). `count_in`: count in with the metronome before recording from a stop. `pre_roll_bars` (0..16): instead, play that many bars of the song before the record point. `loop_merge`: a MIDI loop recording adds each pass to the ones before (cycle merge) instead of keeping each as a take. `monitor`: \"off\" | \"auto\" (hear the audio input while an audio track is armed, except during plain playback) | \"on\". `audio_offset_ms` / `midi_offset_ms` (0..1000): latency compensation, recorded material lands that much earlier.",
        input_schema: || json!({ "type": "object", "properties": {
            "mode": { "enum": ["overdub", "replace", "takes"] },
            "quantize": { "type": ["object", "null"], "properties": {
                "grid": { "type": "number" }, "strength": { "type": "number" }, "ends": { "type": "boolean" },
            } },
            "punch": { "type": ["array", "null"], "items": { "type": "number" } },
            "count_in": { "type": "boolean" },
            "pre_roll_bars": { "type": "integer" },
            "loop_merge": { "type": "boolean" },
            "monitor": { "enum": ["off", "auto", "on"] },
            "audio_offset_ms": { "type": "number" },
            "midi_offset_ms": { "type": "number" },
        } }),
        call: set_record_settings,
    }]
}

const FIELDS: &[&str] = &[
    "mode",
    "quantize",
    "punch",
    "count_in",
    "pre_roll_bars",
    "loop_merge",
    "monitor",
    "audio_offset_ms",
    "midi_offset_ms",
];

fn set_record_settings(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mut patch = Map::new();
    if let Some(o) = a.as_object() {
        for (k, v) in o {
            if !FIELDS.contains(&k.as_str()) {
                return Err(format!(
                    "unknown setting `{k}`; settings: {}",
                    FIELDS.join(", ")
                ));
            }
            patch.insert(k.clone(), v.clone());
        }
    }
    let host = ctx
        .host
        .as_mut()
        .ok_or("no live input here: this MCP server is not running inside the studio")?;
    host.record_settings(&Value::Object(patch))
}

#[cfg(test)]
mod tests {
    use crate::testing::{FakeHost, Studio};
    use serde_json::json;

    #[test]
    fn record_settings_go_to_the_host_and_unknown_fields_are_refused() {
        let mut s = Studio::new();
        assert!(s
            .call("set_record_settings", json!({}))
            .unwrap_err()
            .contains("no live input"));
        s.host = Some(FakeHost::default());
        let v = s.ok(
            "set_record_settings",
            json!({ "monitor": "auto", "audio_offset_ms": 12 }),
        );
        assert_eq!(v["settings"]["monitor"], "auto");
        assert!(s
            .call("set_record_settings", json!({ "monitr": "on" }))
            .unwrap_err()
            .contains("settings:"));
    }
}
