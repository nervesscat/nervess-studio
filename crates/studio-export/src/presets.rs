//! Export presets: the deliveries people make again and again (a streaming master, a CD
//! master, broadcast, stems for a mix engineer, a loop for a sample pack), each a full set of
//! options the Export dialog and the agent tools start from.

use crate::{BitDepth, Channels, Dither, ExportOptions, Format, Normalize, Range, StemOptions};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// "mix" or "stems".
    pub kind: &'static str,
    pub options: ExportOptions,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stems: Option<StemOptions>,
}

fn lufs(lufs: f32, true_peak_db: f32) -> Normalize {
    Normalize::Lufs {
        lufs,
        true_peak_db,
        limit: true,
    }
}

fn opts(format: Format, bit_depth: BitDepth, sample_rate: u32) -> ExportOptions {
    ExportOptions {
        format,
        bit_depth,
        sample_rate,
        // Render at the studio's rate, so the synths sound as they do while playing.
        render_rate: Some(48_000),
        ..Default::default()
    }
}

pub fn presets() -> Vec<Preset> {
    vec![
        Preset {
            id: "streaming",
            name: "Streaming master",
            description: "24-bit WAV at 44.1 kHz, -14 LUFS, true peak under -1 dBTP: what Spotify, YouTube, Tidal and Amazon play without turning it down",
            kind: "mix",
            options: ExportOptions {
                normalize: lufs(-14.0, -1.0),
                ..opts(Format::Wav, BitDepth::Int24, 44_100)
            },
            stems: None,
        },
        Preset {
            id: "apple",
            name: "Apple Music / podcast",
            description: "24-bit WAV at 48 kHz, -16 LUFS, true peak under -1 dBTP",
            kind: "mix",
            options: ExportOptions {
                normalize: lufs(-16.0, -1.0),
                ..opts(Format::Wav, BitDepth::Int24, 48_000)
            },
            stems: None,
        },
        Preset {
            id: "cd",
            name: "CD master",
            description: "16-bit WAV at 44.1 kHz with noise-shaped dither, peaks at -0.3 dBFS",
            kind: "mix",
            options: ExportOptions {
                dither: Dither::Shaped,
                normalize: Normalize::Peak { db: -0.3 },
                ..opts(Format::Wav, BitDepth::Int16, 44_100)
            },
            stems: None,
        },
        Preset {
            id: "archive",
            name: "Archive (lossless)",
            description: "24-bit FLAC at 48 kHz, levels as mixed",
            kind: "mix",
            options: opts(Format::Flac, BitDepth::Int24, 48_000),
            stems: None,
        },
        Preset {
            id: "mastering",
            name: "For mastering",
            description: "32-bit float WAV at 48 kHz, levels as mixed (no normalising, no dither): headroom for the mastering engineer",
            kind: "mix",
            options: ExportOptions {
                tail_seconds: 4.0,
                ..opts(Format::Wav, BitDepth::Float32, 48_000)
            },
            stems: None,
        },
        Preset {
            id: "mp3",
            name: "MP3 320",
            description: "320 kbps MP3 at 44.1 kHz, -14 LUFS, true peak under -1.5 dBTP (headroom for the encoder)",
            kind: "mix",
            options: ExportOptions {
                bitrate_kbps: Some(320),
                normalize: lufs(-14.0, -1.5),
                ..opts(Format::Mp3, BitDepth::Int16, 44_100)
            },
            stems: None,
        },
        Preset {
            id: "web",
            name: "Web preview (Opus)",
            description: "160 kbps Opus, -14 LUFS, true peak under -1.5 dBTP: small files for sharing",
            kind: "mix",
            options: ExportOptions {
                bitrate_kbps: Some(160),
                normalize: lufs(-14.0, -1.5),
                ..opts(Format::Opus, BitDepth::Int16, 48_000)
            },
            stems: None,
        },
        Preset {
            id: "broadcast",
            name: "Broadcast (EBU R128)",
            description: "24-bit WAV at 48 kHz, -23 LUFS, true peak under -1 dBTP",
            kind: "mix",
            options: ExportOptions {
                normalize: lufs(-23.0, -1.0),
                ..opts(Format::Wav, BitDepth::Int24, 48_000)
            },
            stems: None,
        },
        Preset {
            id: "stems",
            name: "Stems for mixing",
            description: "One 24-bit WAV per track at 48 kHz, without the master chain, levels as mixed, a 4 s tail",
            kind: "stems",
            options: ExportOptions {
                tail_seconds: 4.0,
                ..opts(Format::Wav, BitDepth::Int24, 48_000)
            },
            stems: Some(StemOptions {
                master_fx: false,
                ..Default::default()
            }),
        },
        Preset {
            id: "loop",
            name: "Loop for a sample pack",
            description: "The loop region as a 24-bit WAV at 44.1 kHz, no tail, peaks at -1 dBFS",
            kind: "mix",
            options: ExportOptions {
                range: Range::Loop,
                tail_seconds: 0.0,
                normalize: Normalize::Peak { db: -1.0 },
                ..opts(Format::Wav, BitDepth::Int24, 44_100)
            },
            stems: None,
        },
        Preset {
            id: "mono_reference",
            name: "Mono check",
            description: "A mono 24-bit WAV at 48 kHz, as mixed: to hear what a phone speaker keeps",
            kind: "mix",
            options: ExportOptions {
                channels: Channels::Mono,
                ..opts(Format::Wav, BitDepth::Int24, 48_000)
            },
            stems: None,
        },
    ]
}

/// The preset with this id.
pub fn preset(id: &str) -> Option<Preset> {
    presets().into_iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_valid_and_ids_are_unique() {
        let all = presets();
        for p in &all {
            crate::check(&p.options).unwrap_or_else(|e| panic!("{}: {e}", p.id));
            assert!(p.kind == "mix" || p.kind == "stems");
            assert_eq!(p.kind == "stems", p.stems.is_some(), "{}", p.id);
            assert_eq!(all.iter().filter(|q| q.id == p.id).count(), 1);
        }
        assert_eq!(preset("cd").unwrap().options.bit_depth, BitDepth::Int16);
        assert!(preset("nope").is_none());
        // They serialise as the options the server and the dialog take.
        let v = serde_json::to_value(preset("streaming").unwrap()).unwrap();
        assert_eq!(v["options"]["normalize"]["mode"], "lufs");
        let back: ExportOptions = serde_json::from_value(v["options"].clone()).unwrap();
        assert_eq!(back, preset("streaming").unwrap().options);
    }
}
