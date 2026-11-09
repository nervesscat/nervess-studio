use super::*;
use studio_core::Send as TrackSend;
use studio_core::{Actor, Session, Source};

const BITWIG_EXAMPLE: &str = include_str!("../../fixtures/dawproject/bitwig-5.0-example.xml");
const FEATURES: &str = include_str!("../../fixtures/dawproject/features.xml");

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "nervess-dawproject-{name}-{}-{}",
        std::process::id(),
        crate::now_secs()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn wav(seconds: f64, rate: u32) -> Vec<u8> {
    let mut cur = std::io::Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::new(&mut cur, spec).unwrap();
    for i in 0..(seconds * rate as f64) as usize {
        let v = ((i as f32 * 0.05).sin() * 8000.0) as i16;
        w.write_sample(v).unwrap();
        w.write_sample(v).unwrap();
    }
    w.finalize().unwrap();
    cur.into_inner()
}

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in files {
        z.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn run_all(project: &mut Project, import: &Import) {
    for c in &import.commands {
        apply(project, c).unwrap();
    }
}

fn track<'a>(p: &'a Project, name: &str) -> &'a Track {
    p.tracks
        .iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("no track {name:?}"))
}

fn clips_on(p: &Project, track: Id) -> Vec<&studio_core::Clip> {
    let mut c: Vec<_> = p.clips.iter().filter(|c| c.track == track).collect();
    c.sort_by(|a, b| a.start.total_cmp(&b.start));
    c
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

/// A project using most of what the format holds.
fn rich_project(dir: &Path) -> Project {
    std::fs::write(dir.join("loop.wav"), wav(2.0, 48_000)).unwrap();
    let mut p = Project::default();
    let run = |p: &mut Project, c: Command| apply(p, &c).unwrap().created;
    let track = |p: &mut Project, name: &str, kind: TrackKind, color: Option<&str>| {
        run(
            p,
            Command::AddTrack {
                name: name.into(),
                kind,
                color: color.map(str::to_string),
                index: None,
            },
        )[0]
    };
    run(
        &mut p,
        Command::SetProjectName {
            name: "Round & \"Trip\"".into(),
        },
    );
    run(&mut p, Command::SetTempo { bpm: 128.0 });
    run(
        &mut p,
        Command::AddTempoChange {
            beat: 32.0,
            bpm: 140.0,
        },
    );
    run(
        &mut p,
        Command::SetTimeSignature {
            numerator: 7,
            denominator: 8,
        },
    );
    let group = track(&mut p, "Band", TrackKind::Group, Some("#123456"));
    let lead = track(&mut p, "Lead <1>", TrackKind::Instrument, Some("#e0a030"));
    let drums = track(&mut p, "Loop", TrackKind::Audio, None);
    let ret = track(&mut p, "Verb", TrackKind::Return, None);
    run(
        &mut p,
        Command::SetTrackGroup {
            track: lead,
            group: Some(group),
        },
    );
    run(
        &mut p,
        Command::SetTrackGroup {
            track: drums,
            group: Some(group),
        },
    );
    run(
        &mut p,
        Command::SetTrackVolume {
            track: lead,
            volume_db: -6.0,
        },
    );
    run(
        &mut p,
        Command::SetTrackPan {
            track: lead,
            pan: -0.5,
        },
    );
    run(
        &mut p,
        Command::SetTrackMute {
            track: drums,
            mute: true,
        },
    );
    run(
        &mut p,
        Command::SetTrackSolo {
            track: lead,
            solo: true,
        },
    );
    run(
        &mut p,
        Command::SetTrackVolume {
            track: group,
            volume_db: -3.0,
        },
    );
    run(&mut p, Command::SetMasterVolume { volume_db: -1.5 });
    run(
        &mut p,
        Command::SetSend {
            track: lead,
            target: ret,
            level_db: -12.0,
            pre_fader: true,
        },
    );
    let synth = studio_engine::device_infos()
        .into_iter()
        .find(|i| i.role == DeviceRole::Instrument)
        .unwrap();
    run(
        &mut p,
        Command::SetInstrument {
            track: lead,
            kind: synth.kind.into(),
            name: None,
        },
    );
    let inst = p.track(lead).unwrap().instrument.as_ref().unwrap().id;
    let param = synth
        .params
        .iter()
        .find(|p| p.unit != Unit::Choice && p.unit != Unit::Toggle)
        .unwrap();
    let v = param.min + (param.max - param.min) * 0.375;
    run(
        &mut p,
        Command::SetParams {
            device: inst,
            params: [(param.id.to_string(), v)].into(),
        },
    );
    let comp = run(
        &mut p,
        Command::AddEffect {
            track: Some(ret),
            kind: "fx.compressor".into(),
            name: None,
            index: None,
        },
    )[0];
    run(
        &mut p,
        Command::SetParam {
            device: comp,
            param: "threshold".into(),
            value: -30.0,
        },
    );
    run(
        &mut p,
        Command::SetBypass {
            device: comp,
            bypass: true,
        },
    );
    let plugin = run(
        &mut p,
        Command::AddEffect {
            track: None,
            kind: "clap:com.acme.gain".into(),
            name: Some("Acme Gain".into()),
            index: None,
        },
    )[0];
    run(
        &mut p,
        Command::SetDeviceData {
            device: plugin,
            key: STATE_KEY.into(),
            value: plugin_state::encode(b"\x00\x01state\xff"),
        },
    );
    run(
        &mut p,
        Command::SetParam {
            device: plugin,
            param: "7".into(),
            value: 0.25,
        },
    );
    let vst = run(
        &mut p,
        Command::AddEffect {
            track: Some(lead),
            kind: "vst3:0123456789ABCDEF0123456789ABCDEF".into(),
            name: Some("Acme EQ".into()),
            index: None,
        },
    )[0];
    run(
        &mut p,
        Command::SetDeviceData {
            device: vst,
            key: STATE_KEY.into(),
            value: plugin_state::encode(b"component"),
        },
    );
    run(
        &mut p,
        Command::SetDeviceData {
            device: vst,
            key: CONTROLLER_STATE_KEY.into(),
            value: plugin_state::encode(b"controller"),
        },
    );
    let clip = run(
        &mut p,
        Command::AddMidiClip {
            track: lead,
            start: 4.0,
            length: 8.0,
            name: Some("Riff".into()),
        },
    )[0];
    let note = |pitch, start, length, velocity| NoteSpec {
        pitch,
        start,
        length,
        velocity,
    };
    run(
        &mut p,
        Command::AddNotes {
            clip,
            notes: vec![
                note(60, 0.0, 1.0, 0.5),
                note(67, 2.5, 0.25, 1.0),
                note(72, 7.5, 0.5, 0.75),
            ],
        },
    );
    let audio = run(
        &mut p,
        Command::AddAudioClip {
            track: drums,
            start: 2.0,
            length: 3.0,
            source: "loop.wav".into(),
            name: Some("Loop".into()),
        },
    )[0];
    run(
        &mut p,
        Command::SetAudioClip {
            clip: audio,
            offset_seconds: Some(0.25),
            gain_db: None,
            fade_in_beats: Some(0.5),
            fade_out_beats: Some(1.0),
        },
    );
    let lane = |p: &mut Project, target: AutomationTarget, pts: &[(f64, f32)]| {
        let points = pts
            .iter()
            .map(|&(beat, value)| AutomationPoint {
                beat,
                value,
                curve: 0.0,
                shape: studio_core::CurveShape::Linear,
            })
            .collect();
        run(p, Command::AddAutomationLane { target, points });
    };
    lane(
        &mut p,
        AutomationTarget::TrackVolume { track: lead },
        &[(0.0, -24.0), (8.0, 0.0)],
    );
    lane(
        &mut p,
        AutomationTarget::TrackPan { track: lead },
        &[(0.0, -1.0), (4.0, 0.5)],
    );
    lane(&mut p, AutomationTarget::MasterVolume, &[(16.0, -3.0)]);
    lane(
        &mut p,
        AutomationTarget::DeviceParam {
            device: inst,
            param: param.id.into(),
        },
        &[(0.0, param.min), (12.0, param.max)],
    );
    lane(
        &mut p,
        AutomationTarget::DeviceParam {
            device: comp,
            param: "threshold".into(),
        },
        &[(2.0, -40.0), (6.0, -20.0)],
    );
    lane(
        &mut p,
        AutomationTarget::DeviceParam {
            device: plugin,
            param: "9".into(),
        },
        &[(0.0, 0.0), (1.0, 1.0)],
    );
    run(
        &mut p,
        Command::AddMarker {
            beat: 0.0,
            name: Some("Intro".into()),
            color: None,
        },
    );
    run(
        &mut p,
        Command::AddMarker {
            beat: 16.0,
            name: Some("Drop".into()),
            color: Some("#ff8800".into()),
        },
    );
    p
}

#[test]
fn round_trip_keeps_the_project() {
    let dir = tmp("roundtrip");
    let src = rich_project(&dir);
    let (bytes, report) = export(&src, Some(&dir)).unwrap();
    assert_eq!(report.tracks, 4);
    assert_eq!(report.clips, 2);
    assert_eq!(report.notes, 3);
    assert_eq!(report.audio_files, 1);
    assert!(report.missing.is_empty());

    let out = dir.join("in");
    let opts = ImportOptions {
        audio_dir: out.clone(),
        ..Default::default()
    };
    let import = import(&Project::default(), &bytes, &opts).unwrap();
    assert!(import.warnings.is_empty(), "{:?}", import.warnings);
    let mut p = Project::default();
    run_all(&mut p, &import);

    assert_eq!(p.name, src.name);
    assert_eq!(p.tempo_bpm, 128.0);
    assert_eq!(p.tempo_changes, src.tempo_changes);
    assert_eq!(p.time_signature, (7, 8));
    assert!(close(p.master.volume_db as f64, -1.5));
    let names: Vec<_> = p.tracks.iter().map(|t| (t.name.as_str(), t.kind)).collect();
    assert_eq!(
        names,
        [
            ("Band", TrackKind::Group),
            ("Lead <1>", TrackKind::Instrument),
            ("Loop", TrackKind::Audio),
            ("Verb", TrackKind::Return),
        ]
    );
    let band = track(&p, "Band");
    let lead = track(&p, "Lead <1>");
    let lp = track(&p, "Loop");
    let verb = track(&p, "Verb");
    assert_eq!(band.color, "#123456");
    assert_eq!(lead.color, "#e0a030");
    assert_eq!(lead.group, Some(band.id));
    assert_eq!(lp.group, Some(band.id));
    assert!(close(lead.bus.volume_db as f64, -6.0));
    assert!(close(band.bus.volume_db as f64, -3.0));
    assert!(close(lead.bus.pan as f64, -0.5));
    assert!(lp.mute && !lead.mute && lead.solo);
    assert_eq!(lead.sends.len(), 1);
    let TrackSend {
        target,
        level_db,
        pre_fader,
    } = lead.sends[0].clone();
    assert_eq!(target, verb.id);
    assert!(close(level_db as f64, -12.0) && pre_fader);

    // Devices come back exactly.
    let s = src.tracks.iter().find(|t| t.name == "Lead <1>").unwrap();
    let si = s.instrument.as_ref().unwrap();
    let pi = lead.instrument.as_ref().unwrap();
    assert_eq!(
        (&pi.kind, &pi.params, &pi.data),
        (&si.kind, &si.params, &si.data)
    );
    assert_eq!(lead.bus.effects.len(), 1);
    let vst = &lead.bus.effects[0];
    assert_eq!(vst.kind, "vst3:0123456789ABCDEF0123456789ABCDEF");
    assert_eq!(
        plugin_state::decode(&vst.data[STATE_KEY]).unwrap(),
        b"component"
    );
    assert_eq!(
        plugin_state::decode(&vst.data[CONTROLLER_STATE_KEY]).unwrap(),
        b"controller"
    );
    let comp = &verb.bus.effects[0];
    assert_eq!(comp.kind, "fx.compressor");
    assert_eq!(comp.params.get("threshold"), Some(&-30.0));
    assert!(comp.bypass);
    let clap = &p.master.effects[0];
    assert_eq!(
        (clap.kind.as_str(), clap.name.as_str()),
        ("clap:com.acme.gain", "Acme Gain")
    );
    assert_eq!(clap.params.get("7"), Some(&0.25));
    assert_eq!(
        plugin_state::decode(&clap.data[STATE_KEY]).unwrap(),
        b"\x00\x01state\xff"
    );
    assert!(import.plugins.contains(&"clap:com.acme.gain".to_string()));

    // Clips.
    let riff = clips_on(&p, lead.id);
    assert_eq!(riff.len(), 1);
    assert_eq!(
        (riff[0].start, riff[0].length, riff[0].name.as_str()),
        (4.0, 8.0, "Riff")
    );
    let ClipContent::Midi { notes } = &riff[0].content else {
        panic!()
    };
    let got: Vec<_> = notes
        .iter()
        .map(|n| (n.pitch, n.start, n.length, n.velocity))
        .collect();
    assert_eq!(
        got,
        [
            (60, 0.0, 1.0, 0.5),
            (67, 2.5, 0.25, 1.0),
            (72, 7.5, 0.5, 0.75)
        ]
    );
    let a = clips_on(&p, lp.id);
    assert_eq!(a.len(), 1);
    assert!(close(a[0].start, 2.0) && close(a[0].length, 3.0));
    let ClipContent::Audio {
        source,
        offset_seconds,
        fade_in_beats,
        fade_out_beats,
        ..
    } = &a[0].content
    else {
        panic!()
    };
    assert!(close(*offset_seconds, 0.25), "{offset_seconds}");
    assert!(close(*fade_in_beats, 0.5) && close(*fade_out_beats, 1.0));
    assert!(Path::new(source).starts_with(&out));
    assert_eq!(
        std::fs::read(source).unwrap(),
        std::fs::read(dir.join("loop.wav")).unwrap()
    );

    // Automation, target by target, keyed by names so the two projects' ids need not match.
    assert_eq!(import.automation, 6);
    let named = |p: &Project| {
        let mut back: BTreeMap<Id, String> = BTreeMap::new();
        for t in &p.tracks {
            back.insert(t.id, t.name.clone());
            for d in t.instrument.iter().chain(&t.bus.effects) {
                back.insert(d.id, format!("{}/{}", t.name, d.kind));
            }
        }
        for d in &p.master.effects {
            back.insert(d.id, format!("master/{}", d.kind));
        }
        let mut out: Vec<(String, Vec<(f64, f32)>)> = p
            .automation
            .iter()
            .map(|l| {
                let key = match &l.target {
                    AutomationTarget::TrackVolume { track } => format!("vol {}", back[track]),
                    AutomationTarget::TrackPan { track } => format!("pan {}", back[track]),
                    AutomationTarget::MasterVolume => "master".into(),
                    AutomationTarget::SendLevel { .. } => "send".into(),
                    AutomationTarget::DeviceParam { device, param } => {
                        format!("{} {param}", back[device])
                    }
                };
                let pts = l
                    .points
                    .iter()
                    .map(|q| (q.beat, (q.value * 1000.0).round() / 1000.0))
                    .collect();
                (key, pts)
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    };
    assert_eq!(named(&p), named(&src));

    let markers: Vec<_> = p
        .markers
        .iter()
        .map(|m| (m.beat, m.name.as_str(), m.color.as_str()))
        .collect();
    assert_eq!(markers, [(0.0, "Intro", ""), (16.0, "Drop", "#ff8800")]);

    // And a second trip changes nothing more.
    let (again, _) = export(&p, None).unwrap();
    let import2 = super::import(&Project::default(), &again, &opts).unwrap();
    let mut q = Project::default();
    run_all(&mut q, &import2);
    assert_eq!(q.tracks.len(), p.tracks.len());
    assert_eq!(
        q.clips
            .iter()
            .map(|c| (c.start, c.length))
            .collect::<Vec<_>>(),
        p.clips
            .iter()
            .map(|c| (c.start, c.length))
            .collect::<Vec<_>>()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_warped_clip_exports_its_warp_markers_as_warp_points() {
    let dir = tmp("warp");
    std::fs::write(dir.join("loop.wav"), wav(4.0, 48_000)).unwrap();
    let mut s = Session::new(Project::default());
    let me = Actor::human();
    let t = s
        .execute(
            &me,
            Source::Ui,
            Command::AddTrack {
                name: "Loop".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    let c = s
        .execute(
            &me,
            Source::Ui,
            Command::AddAudioClip {
                track: t,
                start: 4.0,
                length: 4.0,
                source: "loop.wav".into(),
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let warp = [
        Command::SetAudioWarp {
            clip: c,
            enabled: Some(true),
            original_bpm: Some(60.0),
            mode: None,
        },
        Command::AddWarpMarker {
            clip: c,
            sample_seconds: 0.0,
            beat: Some(0.0),
            snap: None,
        },
        // The sample's first second over the clip's first beat, its next over three.
        Command::AddWarpMarker {
            clip: c,
            sample_seconds: 1.0,
            beat: Some(1.0),
            snap: None,
        },
        Command::AddWarpMarker {
            clip: c,
            sample_seconds: 2.0,
            beat: Some(4.0),
            snap: None,
        },
    ];
    s.execute_batch(&me, Source::Ui, warp.to_vec()).unwrap();
    let (bytes, report) = export(s.project(), Some(&dir)).unwrap();
    assert!(report
        .warnings
        .iter()
        .all(|w| !w.contains("Loop") || !w.contains("warp")));
    let archive = Archive::read(&bytes).unwrap();
    let xml = std::str::from_utf8(archive.get("project.xml").unwrap()).unwrap();
    let doc = roxmltree::Document::parse(xml).unwrap();
    let points: Vec<(f64, f64)> = doc
        .descendants()
        .filter(|n| n.has_tag_name("Warp"))
        .map(|w| {
            (
                attr_f64(w, "time").unwrap(),
                attr_f64(w, "contentTime").unwrap(),
            )
        })
        .collect();
    assert_eq!(points, vec![(0.0, 0.0), (1.0, 1.0), (4.0, 2.0)]);
    // And back: the clip comes in warped, with a marker on each point.
    let opts = ImportOptions {
        audio_dir: dir.join("in"),
        ..Default::default()
    };
    let import = import(&Project::default(), &bytes, &opts).unwrap();
    let mut p = Project::default();
    run_all(&mut p, &import);
    let ClipContent::Audio { warp, .. } = &p.clips[0].content else {
        panic!()
    };
    assert!(warp.enabled);
    let back: Vec<(f64, f64)> = warp
        .markers
        .iter()
        .map(|m| (m.beat, m.sample_seconds))
        .collect();
    assert_eq!(back.len(), 3, "{back:?}");
    for ((b, s), (eb, es)) in back.iter().zip([(0.0, 0.0), (1.0, 1.0), (4.0, 2.0)]) {
        assert!(close(*b, eb) && close(*s, es), "{back:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn export_is_a_valid_archive() {
    let dir = tmp("archive");
    let src = rich_project(&dir);
    let (bytes, _) = export(&src, Some(&dir)).unwrap();
    let archive = Archive::read(&bytes).unwrap();
    let xml = std::str::from_utf8(archive.get("project.xml").unwrap()).unwrap();
    let doc = roxmltree::Document::parse(xml).unwrap();
    let root = doc.root_element();
    assert_eq!(root.attribute("version"), Some("1.0"));
    assert!(child(root, "Application").is_some());
    // Every id is unique and every reference points at one.
    let mut ids = std::collections::HashSet::new();
    for n in doc.descendants().filter(|n| n.is_element()) {
        if let Some(id) = n.attribute("id") {
            assert!(ids.insert(id.to_string()), "duplicate id {id}");
        }
    }
    for n in doc.descendants().filter(|n| n.is_element()) {
        for a in ["destination", "track", "reference", "parameter"] {
            if let Some(r) = n.attribute(a) {
                assert!(ids.contains(r), "{a}={r} points nowhere");
            }
        }
        // Required attributes of the schema.
        let required: &[&str] = match n.tag_name().name() {
            "Note" => &["time", "duration", "channel", "key"],
            "Audio" => &["channels", "sampleRate", "duration"],
            "BuiltinDevice" | "ClapPlugin" | "Vst3Plugin" | "Compressor" => {
                &["deviceName", "deviceRole"]
            }
            "Volume" | "Pan" | "Tempo" | "RealParameter" => &["unit"],
            "Warps" => &["contentTimeUnit"],
            "Clip" => &["time"],
            _ => &[],
        };
        for a in required {
            assert!(
                n.attribute(*a).is_some(),
                "{} without {a}",
                n.tag_name().name()
            );
        }
    }
    // The generic compressor carries the format's own fields too.
    let c = doc
        .descendants()
        .find(|n| n.has_tag_name("Compressor"))
        .unwrap();
    let th = child(c, "Threshold").unwrap();
    assert_eq!(th.attribute("unit"), Some("decibel"));
    assert_eq!(th.attribute("value"), Some("-30.0"));
    let meta = std::str::from_utf8(archive.get("metadata.xml").unwrap()).unwrap();
    assert!(meta.contains("<Title>Round &amp; &quot;Trip&quot;</Title>"));
    assert!(archive.get("audio/loop.wav").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reads_the_official_bitwig_example() {
    let dir = tmp("bitwig");
    let audio = wav(2.823541666666667, 48_000);
    let bytes = zip_of(&[
        ("project.xml", BITWIG_EXAMPLE.as_bytes()),
        ("audio/Drumfunk3 170bpm.wav", &audio),
        (
            "plugins/d19b1f6e-bbb6-42fe-a6c9-54b41d97a05d.clap-preset",
            b"surge state",
        ),
    ]);
    let opts = ImportOptions {
        audio_dir: dir.clone(),
        ..Default::default()
    };
    let import = import(&Project::default(), &bytes, &opts).unwrap();
    assert_eq!(import.application.as_deref(), Some("Bitwig Studio 5.0"));
    assert_eq!(import.tempo_bpm, Some(149.0));
    assert_eq!(import.tracks, 2, "the master is not a track");
    assert_eq!(import.notes, 9);
    assert_eq!(import.plugins, ["clap:org.surge-synth-team.surge-xt"]);
    let mut p = Project::default();
    run_all(&mut p, &import);
    assert_eq!(p.tempo_bpm, 149.0);
    let bass = track(&p, "Bass");
    assert_eq!(bass.kind, TrackKind::Instrument);
    assert_eq!(bass.color, "#a2eabf");
    let inst = bass.instrument.as_ref().unwrap();
    assert_eq!(inst.kind, "clap:org.surge-synth-team.surge-xt");
    assert_eq!(
        plugin_state::decode(&inst.data[STATE_KEY]).unwrap(),
        b"surge state"
    );
    assert!(close(bass.bus.volume_db as f64, 20.0 * 0.659140f64.log10()));
    assert_eq!(bass.bus.pan, 0.0);
    let c = clips_on(&p, bass.id);
    assert_eq!((c[0].start, c[0].length), (0.0, 8.0));
    let ClipContent::Midi { notes } = &c[0].content else {
        panic!()
    };
    assert!(notes
        .iter()
        .any(|n| n.pitch == 53 && n.start == 1.5 && n.length == 2.5));
    assert!(notes.iter().all(|n| (n.velocity - 0.787402).abs() < 1e-5));

    let drums = track(&p, "Drumloop");
    assert_eq!(drums.kind, TrackKind::Audio);
    let a = clips_on(&p, drums.id);
    assert_eq!(a.len(), 1);
    assert!(close(a[0].start, 0.0) && close(a[0].length, 8.00003433227539));
    assert_eq!(a[0].name, "Drumfunk3 170bpm");
    let ClipContent::Audio {
        source,
        offset_seconds,
        ..
    } = &a[0].content
    else {
        panic!()
    };
    assert_eq!(*offset_seconds, 0.0);
    assert!(source.ends_with("Drumfunk3 170bpm.wav"));
    assert!(Path::new(source).exists());
    // 8 beats at 149 BPM is 3.22 s of a 2.82 s loop: stretched, so it comes in warped, its
    // markers on the file's warp points (the loop's end on the clip's last beat).
    let ClipContent::Audio { warp, .. } = &a[0].content else {
        panic!()
    };
    assert!(warp.enabled, "{warp:?}");
    let last = warp.markers.last().unwrap();
    assert!((last.beat - a[0].length).abs() < 1e-6, "{warp:?}");
    assert!(
        import.warnings.iter().any(|w| w.contains("time-stretched")),
        "{:?}",
        import.warnings
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reads_every_feature_of_the_schema() {
    let dir = tmp("features");
    let audio = wav(3.097, 44_100);
    let preset = vstpreset::write("ABCDEF0123456789ABCDEF0123456789", b"comp", Some(b"cont"));
    let bytes = zip_of(&[
        ("project.xml", FEATURES.as_bytes()),
        ("audio/white-glasses.wav", &audio),
        ("plugins/bigsynth.vstpreset", &preset),
    ]);
    let opts = ImportOptions {
        audio_dir: dir.clone(),
        ..Default::default()
    };
    let import = import(&Project::default(), &bytes, &opts).unwrap();
    let mut p = Project::default();
    run_all(&mut p, &import);

    assert_eq!(p.time_signature, (3, 4));
    assert_eq!(p.tempo_bpm, 155.0);
    assert_eq!(p.tempo_changes.len(), 1);
    assert_eq!(
        (p.tempo_changes[0].beat, p.tempo_changes[0].bpm),
        (48.0, 140.0)
    );
    assert!(close(p.master.volume_db as f64, -6.0206));

    // Mixer.
    let t1 = track(&p, "Track 1");
    assert_eq!(t1.color, "#111111");
    assert!(t1.mute && t1.solo);
    assert!(close(t1.bus.pan as f64, -0.5));
    assert!(close(t1.bus.volume_db as f64, -6.0206));
    let rev = track(&p, "Reverb");
    assert_eq!(rev.kind, TrackKind::Return);
    assert_eq!(t1.sends.len(), 1);
    assert_eq!(t1.sends[0].target, rev.id);
    assert!(t1.sends[0].pre_fader && close(t1.sends[0].level_db as f64, -12.0412));

    // Groups nest.
    let drums = track(&p, "Drums");
    assert_eq!(drums.kind, TrackKind::Group);
    assert!(close(drums.bus.volume_db as f64, -6.0));
    assert_eq!(track(&p, "Kick").group, Some(drums.id));
    assert_eq!(track(&p, "Loop").group, Some(drums.id));
    assert_eq!(track(&p, "Loop").kind, TrackKind::Audio);

    // Devices: the generic compressor maps onto fx.compressor, a VST3 keeps its state.
    let comp = &rev.bus.effects[0];
    assert_eq!(comp.kind, "fx.compressor");
    assert_eq!(comp.params["threshold"], -20.0);
    assert_eq!(comp.params["ratio"], 3.0);
    assert!((comp.params["attack"] - 5.0).abs() < 1e-4);
    assert!((comp.params["release"] - 200.0).abs() < 1e-3);
    let lead = track(&p, "Lead");
    let big = lead.instrument.as_ref().unwrap();
    assert_eq!(big.kind, "vst3:ABCDEF0123456789ABCDEF0123456789");
    assert_eq!(big.name, "Big Synth");
    assert!(big.bypass);
    assert_eq!(plugin_state::decode(&big.data[STATE_KEY]).unwrap(), b"comp");
    assert_eq!(
        plugin_state::decode(&big.data[CONTROLLER_STATE_KEY]).unwrap(),
        b"cont"
    );
    assert!(lead.bus.effects.is_empty());
    let w = import.warnings.join("\n");
    for expect in [
        "Other Chorus",
        "Arpeggiator",
        "Limiter",
        "per-note expression",
        // The mute lane: the model automates volume, pan and device parameters.
        "1 automation lane(s)",
    ] {
        assert!(w.contains(expect), "no warning about {expect}: {w}");
    }

    // Automation: fader (linear gain into dB), pan with steps, a generic compressor's
    // threshold and release (seconds into ms), the master.
    assert_eq!(import.automation, 5);
    let lane = |target: AutomationTarget| {
        p.lane_for(&target)
            .unwrap_or_else(|| panic!("no lane for {target:?}"))
            .points
            .iter()
            .map(|q| (q.beat, q.value))
            .collect::<Vec<_>>()
    };
    let vol = lane(AutomationTarget::TrackVolume { track: t1.id });
    assert_eq!(vol.len(), 2);
    assert_eq!(vol[0], (0.0, -144.0));
    assert!(vol[1].0 == 8.0 && vol[1].1.abs() < 1e-4);
    assert_eq!(
        lane(AutomationTarget::TrackPan { track: t1.id }),
        [(0.0, -1.0), (4.0, -1.0), (4.0, 1.0)]
    );
    assert_eq!(
        lane(AutomationTarget::DeviceParam {
            device: comp.id,
            param: "threshold".into()
        }),
        [(0.0, -30.0), (16.0, -10.0)]
    );
    let rel = lane(AutomationTarget::DeviceParam {
        device: comp.id,
        param: "release".into(),
    });
    assert!((rel[0].1 - 100.0).abs() < 1e-3);
    let master = lane(AutomationTarget::MasterVolume);
    assert!(master[0].1.abs() < 1e-4 && (master[1].1 + 6.0206).abs() < 1e-3);

    // Clips: notes cut at the clip's end, a loop unrolled, an alias clip played.
    let c = clips_on(&p, t1.id);
    assert_eq!(
        c.iter().map(|c| (c.start, c.length)).collect::<Vec<_>>(),
        [(0.0, 4.0), (8.0, 8.0), (32.0, 4.0)]
    );
    let notes = |c: &studio_core::Clip| match &c.content {
        ClipContent::Midi { notes } => notes
            .iter()
            .map(|n| (n.pitch, n.start, n.length))
            .collect::<Vec<_>>(),
        _ => panic!(),
    };
    assert_eq!(
        notes(c[0]),
        [(36, 0.0, 0.5), (48, 0.5, 0.5), (40, 3.5, 0.5)]
    );
    assert_eq!(notes(c[2]), notes(c[0]));
    let looped = notes(c[1]);
    assert_eq!(
        looped.iter().map(|n| n.1).collect::<Vec<_>>(),
        [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]
    );
    // Loose notes on a lane get a clip around them.
    let l = clips_on(&p, lead.id);
    assert_eq!((l[0].start, l[0].length), (16.0, 4.0));

    // Audio: a warped clip with fades, and one in seconds.
    let a = clips_on(&p, track(&p, "Loop").id);
    assert_eq!(a.len(), 2);
    let ClipContent::Audio {
        offset_seconds,
        fade_in_beats,
        fade_out_beats,
        source,
        ..
    } = &a[0].content
    else {
        panic!()
    };
    assert!(
        close(a[0].start, 4.0) && close(a[0].length, 7.0),
        "{} {}",
        a[0].start,
        a[0].length
    );
    assert!(close(*offset_seconds, 3.097 / 8.0), "{offset_seconds}");
    assert!(close(*fade_in_beats, 0.25) && close(*fade_out_beats, 0.25));
    let ClipContent::Audio {
        offset_seconds: off2,
        fade_in_beats: fi2,
        source: src2,
        ..
    } = &a[1].content
    else {
        panic!()
    };
    // 12 s at 155 BPM.
    assert!(close(a[1].start, 12.0 * 155.0 / 60.0), "{}", a[1].start);
    assert!(
        close(a[1].length, (3.097 - 0.5) * 155.0 / 60.0),
        "{}",
        a[1].length
    );
    assert!(close(*off2, 0.5));
    assert!(close(*fi2, 0.1 * 155.0 / 60.0));
    assert_eq!(source, src2, "one file extracted once");
    assert_eq!(import.audio_files.len(), 1);
    assert!(!import.warnings.iter().any(|w| w.contains("stretched")));

    let m: Vec<_> = p
        .markers
        .iter()
        .map(|m| (m.beat, m.name.as_str(), m.color.as_str()))
        .collect();
    assert_eq!(m, [(0.0, "Verse", ""), (24.0, "Chorus", "#00ff00")]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_into_a_project_adds_tracks_only() {
    let dir = tmp("into");
    let mut p = Project::default();
    apply(&mut p, &Command::SetTempo { bpm: 90.0 }).unwrap();
    apply(
        &mut p,
        &Command::AddTrack {
            name: "Mine".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        },
    )
    .unwrap();
    let bytes = zip_of(&[("project.xml", FEATURES.as_bytes())]);
    let opts = ImportOptions {
        audio_dir: dir.clone(),
        at: 8.0,
        ..Default::default()
    };
    let import = import(&p, &bytes, &opts).unwrap();
    run_all(&mut p, &import);
    assert_eq!(p.tempo_bpm, 90.0);
    assert!(p.markers.is_empty());
    assert_eq!(p.tracks[0].name, "Mine");
    let t1 = track(&p, "Track 1");
    assert_eq!(clips_on(&p, t1.id)[0].start, 8.0);
    // The archive lacked the audio: the clips still come, pointing where it would be.
    assert!(import
        .warnings
        .iter()
        .any(|w| w.contains("white-glasses.wav")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bad_archives_are_errors() {
    let opts = ImportOptions::default();
    assert!(import(&Project::default(), b"not a zip", &opts).is_err());
    let no_project = zip_of(&[("metadata.xml", b"<MetaData/>")]);
    assert!(import(&Project::default(), &no_project, &opts).is_err());
    let broken = zip_of(&[("project.xml", b"<Project><oops")]);
    assert!(import(&Project::default(), &broken, &opts).is_err());
}

#[test]
fn vstpreset_round_trip() {
    let p = vstpreset::write("0123", b"abc", None);
    assert_eq!(vstpreset::read(&p), Some((b"abc".to_vec(), None)));
    let p = vstpreset::write("0123456789ABCDEF0123456789ABCDEF", b"", Some(b"ctl"));
    assert_eq!(
        vstpreset::read(&p),
        Some((Vec::new(), Some(b"ctl".to_vec())))
    );
    assert_eq!(&p[8..40], b"0123456789ABCDEF0123456789ABCDEF");
    assert_eq!(vstpreset::read(b"VST3short"), None);
}

#[test]
fn open_makes_a_project_and_export_file_writes_one() {
    let dir = tmp("open");
    let src = rich_project(&dir);
    let file = dir.join("song.dawproject");
    export_file(&src, Some(&dir), &file).unwrap();
    let (p, import) = open(&file, &dir.join("audio")).unwrap();
    assert_eq!(p.name, src.name);
    assert_eq!(p.tracks.len(), 4);
    assert_eq!(import.clips, 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn meter_changes_and_song_info_go_out_and_come_back() {
    let mut src = Project::default();
    for cmd in [
        Command::SetTimeSignature {
            numerator: 4,
            denominator: 4,
        },
        Command::AddMeterChange {
            beat: 16.0,
            numerator: 7,
            denominator: 8,
        },
        Command::AddMeterChange {
            beat: 23.0,
            numerator: 4,
            denominator: 4,
        },
        Command::SetProjectInfo {
            artist: Some("The Nervess".into()),
            genre: Some("Synthwave".into()),
            key: None,
            notes: Some("Bridge needs a fill".into()),
            tags: None,
        },
    ] {
        apply(&mut src, &cmd).unwrap();
    }
    let (bytes, _) = export(&src, None).unwrap();
    let archive = Archive::read(&bytes).unwrap();
    let meta = std::str::from_utf8(archive.get("metadata.xml").unwrap()).unwrap();
    assert!(
        meta.contains("<Artist>The Nervess</Artist>") && meta.contains("<Genre>Synthwave</Genre>")
    );
    let xml = std::str::from_utf8(archive.get("project.xml").unwrap()).unwrap();
    assert!(xml.contains("<TimeSignaturePoint time=\"16.0\" numerator=\"7\" denominator=\"8\"/>"));

    let dir = tmp("meters");
    let opts = ImportOptions {
        audio_dir: dir.clone(),
        ..Default::default()
    };
    let im = import(&Project::default(), &bytes, &opts).unwrap();
    let mut p = Project::default();
    run_all(&mut p, &im);
    assert_eq!(p.time_signature, (4, 4));
    assert_eq!(p.meter_changes, src.meter_changes);
    assert_eq!(p.info.artist, "The Nervess");
    assert_eq!(p.info.genre, "Synthwave");
    assert_eq!(p.info.notes, "Bridge needs a fill");

    // Our own "Made with" comment is not taken for the song's notes.
    let (plain, _) = export(&Project::default(), None).unwrap();
    let im = import(&Project::default(), &plain, &opts).unwrap();
    let mut q = Project::default();
    run_all(&mut q, &im);
    assert!(q.info.notes.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
