//! Exports of small projects in every format, and golden checksums of the encoders and dither
//! on a fixed signal (so a change to a byte of any format is a deliberate one).

use super::*;
use studio_core::{apply, Command, NoteSpec, TrackKind};

fn two_tracks() -> Project {
    let mut p = Project::default();
    p.name = "Night Drive".into();
    p.tempo_bpm = 240.0;
    for pitch in [48, 72] {
        let track = apply(
            &mut p,
            &Command::AddTrack {
                name: format!("T{pitch}"),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
        apply(
            &mut p,
            &Command::SetInstrument {
                track,
                kind: "synth.basic".into(),
                name: None,
            },
        )
        .unwrap();
        let clip = apply(
            &mut p,
            &Command::AddMidiClip {
                track,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )
        .unwrap()
        .created[0];
        let notes = vec![NoteSpec {
            pitch,
            start: 0.0,
            length: 3.0,
            velocity: 0.9,
        }];
        apply(&mut p, &Command::AddNotes { clip, notes }).unwrap();
    }
    p
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("studio-export-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn quiet() -> impl FnMut(&Progress) -> bool {
    |_| true
}

/// 64-bit FNV-1a.
fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, &x| {
        (h ^ x as u64).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// A fixed stereo test signal: a triangle wave fading out, quiet enough at the end that the
/// dither matters, with a little difference between the channels. Plain arithmetic only (no
/// `sin`), so it is the same bits on every platform.
fn signal() -> Vec<Vec<f32>> {
    let n = 4_800;
    let tone = |offset: usize| -> Vec<f32> {
        (0..n)
            .map(|i| {
                let fade = 1.0 - i as f64 / n as f64;
                let env = 0.8 * fade * fade * fade * fade;
                // A 400 Hz triangle at 48 kHz: 120 samples a period.
                let ph = ((i + offset) % 120) as f64 / 120.0;
                let tri = if ph < 0.5 {
                    4.0 * ph - 1.0
                } else {
                    3.0 - 4.0 * ph
                };
                (env * tri) as f32
            })
            .collect()
    };
    vec![tone(0), tone(7)]
}

fn golden_tags() -> Tags {
    Tags {
        title: Some("Golden".into()),
        artist: Some("Nervess".into()),
        album: Some("Tests".into()),
        isrc: Some("USS1Z2600001".into()),
        encoder: "nervess-studio".into(),
        ..Default::default()
    }
}

#[test]
fn golden_encoders_and_dither() {
    let ch = signal();
    let cases = [
        (Format::Wav, BitDepth::Int16, Dither::None),
        (Format::Wav, BitDepth::Int16, Dither::Tpdf),
        (Format::Wav, BitDepth::Int16, Dither::Shaped),
        (Format::Wav, BitDepth::Int24, Dither::Tpdf),
        (Format::Wav, BitDepth::Float32, Dither::Tpdf),
        (Format::Flac, BitDepth::Int16, Dither::Tpdf),
        (Format::Flac, BitDepth::Int16, Dither::Shaped),
        (Format::Flac, BitDepth::Int24, Dither::None),
    ];
    let got: Vec<String> = cases
        .iter()
        .map(|&(format, bit_depth, dither)| {
            let opts = ExportOptions {
                format,
                bit_depth,
                dither,
                ..Default::default()
            };
            let b = encode(&ch, &opts, &golden_tags()).unwrap();
            format!("{format:?} {bit_depth:?} {dither:?} {:016x}", fnv(&b))
        })
        .collect();
    let want = GOLDEN.lines().map(str::trim).filter(|l| !l.is_empty());
    assert_eq!(
        got,
        want.collect::<Vec<_>>(),
        "golden checksums changed: if on purpose, paste:\n{}",
        got.join("\n")
    );
}

const GOLDEN: &str = "
    Wav Int16 None f54996a9ac051b09
    Wav Int16 Tpdf 6b73e17fcd71a025
    Wav Int16 Shaped 622c709b22bf1d0d
    Wav Int24 Tpdf 7d41fe25a0261d22
    Wav Float32 Tpdf ff3e1e6e83bafd44
    Flac Int16 Tpdf 135dabe2cfa0fe05
    Flac Int16 Shaped fc61fbb62cf3b8f5
    Flac Int24 None 978427e03d952ffe
";

#[test]
fn exports_every_format_and_decodes() {
    let d = dir("formats");
    let p = two_tracks();
    let base = ExportOptions {
        tail_seconds: 0.5,
        ..Default::default()
    };
    // 4 beats at 240 bpm = 1 s, plus the tail.
    let frames = |sr: u32| (1.5 * sr as f64).round() as usize;
    for (format, depth) in [
        (Format::Wav, BitDepth::Int16),
        (Format::Wav, BitDepth::Int24),
        (Format::Wav, BitDepth::Float32),
        (Format::Flac, BitDepth::Int16),
        (Format::Flac, BitDepth::Int24),
    ] {
        let opts = ExportOptions {
            format,
            bit_depth: depth,
            ..base.clone()
        };
        let e = export_mix(
            &p,
            &d.join(format!("mix {depth:?}")),
            &opts,
            None,
            &mut quiet(),
        )
        .unwrap();
        assert_eq!(e.path.extension().unwrap(), format.ext());
        assert!(e.loudness.integrated_lufs.unwrap() > -40.0, "{e:?}");
        match format {
            Format::Wav => {
                let r = hound::WavReader::open(&e.path).unwrap();
                assert_eq!(r.spec().bits_per_sample as u32, depth.bits());
                assert_eq!(r.duration() as usize, frames(48_000));
            }
            Format::Flac => {
                let r = claxon::FlacReader::open(&e.path).unwrap();
                assert_eq!(r.streaminfo().bits_per_sample, depth.bits());
                assert_eq!(r.streaminfo().samples, Some(frames(48_000) as u64));
                assert_eq!(r.get_tag("TITLE").next(), Some("Night Drive"));
            }
            _ => unreachable!(),
        }
    }
    // FLAC at 32-bit float is refused, not silently written as something else.
    let bad = ExportOptions {
        format: Format::Flac,
        bit_depth: BitDepth::Float32,
        ..base.clone()
    };
    assert!(export_mix(&p, &d.join("x"), &bad, None, &mut quiet()).is_err());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn sample_rate_conversion_mono_and_loudness_target() {
    let d = dir("src");
    let p = two_tracks();
    let opts = ExportOptions {
        sample_rate: 44_100,
        render_rate: Some(48_000),
        channels: Channels::Mono,
        tail_seconds: 0.5,
        normalize: Normalize::Lufs {
            lufs: -16.0,
            true_peak_db: -1.0,
            limit: true,
        },
        ..Default::default()
    };
    let e = export_mix(&p, &d, &opts, None, &mut quiet()).unwrap();
    assert_eq!(e.path, d.join("Night Drive.wav"));
    let r = hound::WavReader::open(&e.path).unwrap();
    assert_eq!((r.spec().sample_rate, r.spec().channels), (44_100, 1));
    assert_eq!(r.duration(), 66_150);
    let i = e.loudness.integrated_lufs.unwrap();
    assert!((i + 16.0).abs() < 0.5, "{i}");
    assert!(e.loudness.true_peak_db <= -0.9, "{:?}", e.loudness);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn ranges_loop_and_selection() {
    let mut p = two_tracks();
    assert!(span(&p, &Range::Loop, 0.0).is_err());
    p.loop_region = Some((1.0, 3.0));
    let (from, secs) = span(&p, &Range::Loop, 0.0).unwrap();
    assert_eq!((from, secs), (1.0, 0.5));
    let sel = Range::Selection {
        from_beats: 2.0,
        to_beats: 2.0,
    };
    assert!(span(&p, &sel, 1.0).is_err());
    let sel = Range::Selection {
        from_beats: 0.0,
        to_beats: 2.0,
    };
    assert_eq!(span(&p, &sel, 0.25).unwrap(), (0.0, 0.75));
    let json: Range =
        serde_json::from_str(r#"{"kind":"selection","from_beats":1,"to_beats":2}"#).unwrap();
    assert_eq!(
        json,
        Range::Selection {
            from_beats: 1.0,
            to_beats: 2.0
        }
    );
    let opts: ExportOptions = serde_json::from_str(
        r#"{"format":"flac","bit_depth":"16","dither":"shaped","normalize":{"mode":"lufs","lufs":-14}}"#,
    )
    .unwrap();
    assert_eq!(opts.format, Format::Flac);
    assert_eq!(
        opts.normalize,
        Normalize::Lufs {
            lufs: -14.0,
            true_peak_db: -1.0,
            limit: true
        }
    );
}

#[test]
fn stems_take_the_mix_gain_and_progress_reaches_one_and_cancels() {
    let d = dir("stems");
    let p = two_tracks();
    let opts = ExportOptions {
        tail_seconds: 0.0,
        normalize: Normalize::Peak { db: -1.0 },
        bit_depth: BitDepth::Float32,
        ..Default::default()
    };
    let stems = StemOptions {
        mix: true,
        ..Default::default()
    };
    let mut seen = Vec::new();
    let files = export_stems(&p, &d, &opts, &stems, None, &mut |pr: &Progress| {
        seen.push(pr.fraction);
        true
    })
    .unwrap();
    assert_eq!(files.len(), 3);
    assert_eq!(files[1].path, d.join("01 T48.wav"));
    assert!(files[1..].iter().all(|f| f.gain_db == files[0].gain_db));
    assert!(seen.windows(2).all(|w| w[1] >= w[0] - 1e-6), "{seen:?}");
    assert!((seen.last().unwrap() - 1.0).abs() < 1e-6);
    // The stems sum back to the mix (float, the same gain, a linear master).
    let read = |p: &Path| -> Vec<f32> {
        hound::WavReader::open(p)
            .unwrap()
            .samples::<f32>()
            .map(|s| s.unwrap())
            .collect()
    };
    let mix = read(&files[0].path);
    let (a, b) = (read(&files[1].path), read(&files[2].path));
    let err = mix
        .iter()
        .zip(a.iter().zip(&b))
        .fold(0f32, |m, (x, (y, z))| m.max((x - y - z).abs()));
    assert!(err < 1e-4, "{err}");

    // Cancelling stops at once with nothing more written.
    let mut calls = 0;
    let r = export_stems(
        &p,
        &d.join("cancelled"),
        &opts,
        &StemOptions::default(),
        None,
        &mut |_: &Progress| {
            calls += 1;
            calls < 2
        },
    );
    assert!(matches!(r, Err(Error::Cancelled)), "{r:?}");
    assert!(!d.join("cancelled").exists());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn lossy_formats_export_with_their_bit_rates_and_rates() {
    let d = dir("lossy");
    let p = two_tracks();
    for (format, rate, kbps) in [
        (Format::Mp3, 44_100, Some(256)),
        (Format::Ogg, 48_000, None),
        (Format::Opus, 44_100, Some(96)),
    ] {
        let opts = ExportOptions {
            format,
            sample_rate: rate,
            bitrate_kbps: kbps,
            tail_seconds: 0.5,
            ..Default::default()
        };
        let e = export_mix(&p, &d.join("mix"), &opts, None, &mut quiet()).unwrap();
        assert_eq!(e.path, d.join(format!("mix.{}", format.ext())));
        assert!(e.path.is_file() && e.bytes > 1_000, "{e:?}");
        let want = kbps.unwrap_or(format.bitrates_kbps().1);
        assert_eq!(e.bitrate_kbps, Some(want));
        // Opus is always written at 48 kHz.
        let file_rate = if format == Format::Opus { 48_000 } else { rate };
        assert_eq!(e.sample_rate, file_rate);
        assert!((e.seconds - 1.5).abs() < 1e-3);
    }
    let bad = ExportOptions {
        format: Format::Mp3,
        sample_rate: 96_000,
        ..Default::default()
    };
    assert!(export_mix(&p, &d.join("x"), &bad, None, &mut quiet()).is_err());
    let bad = ExportOptions {
        format: Format::Ogg,
        bitrate_kbps: Some(7),
        ..Default::default()
    };
    assert!(export_mix(&p, &d.join("x"), &bad, None, &mut quiet()).is_err());
    assert_eq!(formats().len(), 5);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn wrap_folds_the_tail_onto_the_start() {
    let mut x = vec![1.0, 2.0, 3.0, 10.0, 20.0, 30.0, 100.0];
    wrap(&mut x, 3);
    assert_eq!(x, vec![111.0, 22.0, 33.0]);
    let mut short = vec![1.0, 2.0];
    wrap(&mut short, 3);
    assert_eq!(short, vec![1.0, 2.0]);
}

#[test]
fn a_wrapped_loop_is_exactly_the_loop_long_and_sections_follow_markers() {
    let d = dir("sections");
    let mut p = two_tracks();
    p.loop_region = Some((0.0, 2.0));
    let opts = ExportOptions {
        range: Range::Loop,
        tail_seconds: 1.0,
        wrap_tail: true,
        bit_depth: BitDepth::Float32,
        ..Default::default()
    };
    let e = export_mix(&p, &d.join("loop"), &opts, None, &mut quiet()).unwrap();
    // 2 beats at 240 bpm.
    assert_eq!(hound::WavReader::open(&e.path).unwrap().duration(), 24_000);

    assert!(export_sections(&p, &d, &ExportOptions::default(), None, &mut quiet()).is_err());
    for (beat, name) in [(0.0, "Intro"), (2.0, "")] {
        apply(
            &mut p,
            &Command::AddMarker {
                beat,
                name: Some(name.into()),
                color: None,
            },
        )
        .unwrap();
    }
    let opts = ExportOptions {
        tail_seconds: 0.0,
        ..Default::default()
    };
    let files = export_sections(&p, &d, &opts, None, &mut quiet()).unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].path, d.join("01 Intro.wav"));
    assert_eq!(files[1].path, d.join("02 Section 2.wav"));
    // Beats 0-2 and 2-4 (the end of the song) at 240 bpm: 0.5 s each.
    assert!(
        files.iter().all(|f| (f.seconds - 0.5).abs() < 1e-3),
        "{files:?}"
    );
    let marker = p.markers[1].id;
    assert_eq!(
        span(&p, &Range::Marker { id: marker }, 0.0).unwrap(),
        (2.0, 0.5)
    );
    assert!(span(&p, &Range::Marker { id: 9_999 }, 0.0).is_err());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_file_that_cannot_be_written_fails_before_the_render() {
    let d = dir("unwritable");
    // A folder's place taken by a file: no folder can be made there, whoever runs the test.
    std::fs::write(d.join("taken"), b"x").unwrap();
    let mut stages = Vec::new();
    let err = export_mix(
        &two_tracks(),
        &d.join("taken").join("mix.wav"),
        &ExportOptions::default(),
        None,
        &mut |p: &Progress| {
            stages.push(p.stage.to_string());
            true
        },
    )
    .unwrap_err();
    assert!(matches!(err, Error::Io { .. }), "{err}");
    assert!(stages.is_empty(), "rendered first: {stages:?}");
}
