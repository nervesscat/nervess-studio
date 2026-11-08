use super::*;

/// Writes FLP events, as FL Studio 20 does.
#[derive(Default)]
struct Writer {
    events: Vec<u8>,
}

impl Writer {
    fn byte(&mut self, id: u8, v: u8) -> &mut Self {
        self.events.extend([id, v]);
        self
    }
    fn word(&mut self, id: u8, v: u16) -> &mut Self {
        self.events.push(id);
        self.events.extend(v.to_le_bytes());
        self
    }
    fn dword(&mut self, id: u8, v: u32) -> &mut Self {
        self.events.push(id);
        self.events.extend(v.to_le_bytes());
        self
    }
    fn data(&mut self, id: u8, d: &[u8]) -> &mut Self {
        self.events.push(id);
        let mut n = d.len();
        loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                self.events.push(b);
                break;
            }
            self.events.push(b | 0x80);
        }
        self.events.extend(d);
        self
    }
    fn text(&mut self, id: u8, s: &str) -> &mut Self {
        let mut d: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        d.extend([0, 0]);
        self.data(id, &d)
    }
    fn ascii(&mut self, id: u8, s: &str) -> &mut Self {
        let mut d = s.as_bytes().to_vec();
        d.push(0);
        self.data(id, &d)
    }
    fn finish(&self, ppq: u16) -> Vec<u8> {
        let mut out = b"FLhd".to_vec();
        out.extend(6u32.to_le_bytes());
        out.extend(0i16.to_le_bytes());
        out.extend(3u16.to_le_bytes());
        out.extend(ppq.to_le_bytes());
        out.extend(b"FLdt");
        out.extend((self.events.len() as u32).to_le_bytes());
        out.extend(&self.events);
        out
    }
}

fn note(position: u32, channel: u16, length: u32, key: u16, velocity: u8) -> Vec<u8> {
    let mut n = Vec::with_capacity(24);
    n.extend(position.to_le_bytes());
    n.extend(0x4000u16.to_le_bytes()); // flags
    n.extend(channel.to_le_bytes());
    n.extend(length.to_le_bytes());
    n.extend(key.to_le_bytes());
    n.extend(0u16.to_le_bytes()); // group
    n.extend([120, 0, 64, 0, 64, velocity, 128, 128]);
    n
}

fn item(position: u32, index: u16, length: u32, track: u16, start_offset: f32) -> Vec<u8> {
    let mut i = Vec::with_capacity(32);
    i.extend(position.to_le_bytes());
    i.extend(PATTERN_BASE.to_le_bytes());
    i.extend(index.to_le_bytes());
    i.extend(length.to_le_bytes());
    i.extend((TRACK_TOP - track).to_le_bytes());
    i.extend(0u16.to_le_bytes());
    i.extend([120, 0]);
    i.extend(64u16.to_le_bytes());
    i.extend([64, 100, 128, 128]);
    i.extend(start_offset.to_le_bytes());
    i.extend((-1.0f32).to_le_bytes());
    i
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("nervess-flp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A small FL 20 project: three channels (a 3x Osc, a sampler with a kick, an audio clip),
/// two patterns, two playlist arrangements, markers.
fn song(dir: &Path) -> Vec<u8> {
    std::fs::write(dir.join("loop.wav"), b"RIFF").unwrap();
    let ppq = 96u16;
    let mut w = Writer::default();
    w.ascii(VERSION, "20.8.4.2576")
        .text(TITLE, "Night Drive")
        .dword(TEMPO, 128_500)
        .byte(TIME_SIG_NUM, 3)
        .byte(TIME_SIG_BEAT, 4);
    // Pattern 1: a bass line on channel 0 and kicks (step notes, no length) on channel 1.
    let mut p1 = Vec::new();
    p1.extend(note(0, 0, 48, 36, 100));
    p1.extend(note(96, 0, 48, 43, 128));
    p1.extend(note(0, 1, 0, 60, 100));
    p1.extend(note(192, 1, 0, 60, 64));
    p1.extend(note(400, 0, 48, 40, 100)); // past the 4-beat item: cut off
    w.word(PATTERN_NEW, 1).data(PATTERN_NOTES, &p1);
    // Pattern 2: chords on channel 0.
    let mut p2 = Vec::new();
    for k in [60u16, 64, 67] {
        p2.extend(note(0, 0, 192, k, 90));
    }
    w.word(PATTERN_NEW, 2).data(PATTERN_NOTES, &p2);
    w.word(PATTERN_NEW, 1).text(PATTERN_NAME, "Groove");
    w.word(PATTERN_NEW, 2).text(PATTERN_NAME, "Chords");
    w.word(CHANNEL_NEW, 0)
        .byte(CHANNEL_TYPE, 2)
        .text(PLUGIN_INTERNAL_NAME, "3x Osc")
        .text(PLUGIN_NAME, "Bass")
        .dword(CHANNEL_COLOR, 0x0030_a0e0); // FL keeps 0x00BBGGRR
    w.word(CHANNEL_NEW, 1)
        .byte(CHANNEL_TYPE, 0)
        .text(PLUGIN_INTERNAL_NAME, "")
        .text(PLUGIN_NAME, "Kick")
        .text(
            SAMPLE_PATH,
            "%FLStudioFactoryData%\\Data\\Patches\\Kick.wav",
        );
    w.word(CHANNEL_NEW, 2)
        .byte(CHANNEL_TYPE, 4)
        .text(PLUGIN_NAME, "Loop")
        .text(SAMPLE_PATH, "loop.wav");
    w.word(CHANNEL_NEW, 3)
        .byte(CHANNEL_TYPE, 5)
        .text(PLUGIN_NAME, "Cutoff");
    // Arrangement 0 (the current one).
    w.word(ARRANGEMENT_NEW, 0).text(TEXT + 49, "Main");
    let mut items = Vec::new();
    items.extend(item(0, PATTERN_BASE + 1, 384, 0, f32::NAN));
    items.extend(item(384, PATTERN_BASE + 1, 192, 0, 96.0)); // starts a beat into it
    items.extend(item(384, PATTERN_BASE + 2, 384, 1, -1.0));
    items.extend(item(0, 2, 768, 2, -1.0));
    items.extend(item(0, 3, 768, 3, -1.0));
    w.data(PLAYLIST, &items);
    w.dword(MARKER_POSITION, 0).text(MARKER_NAME, "Intro");
    w.dword(MARKER_POSITION, 384).text(MARKER_NAME, "Drop");
    w.dword(MARKER_POSITION, SIGNATURE_MARKER + 768)
        .text(MARKER_NAME, "4/4");
    for i in 0..3 {
        w.data(TRACK_DATA, &[0; 8]);
        w.text(TRACK_NAME, &format!("Track {i}"));
    }
    w.word(ARRANGEMENT_NEW, 1).text(TEXT + 49, "Alt");
    w.word(ARRANGEMENT_CURRENT, 0);
    // The mixer: a plugin name that is not a channel's.
    w.dword(INSERT_OUTPUT, 0)
        .text(PLUGIN_INTERNAL_NAME, "Fruity Limiter");
    w.finish(ppq)
}

fn run_all(p: &mut Project, i: &Import) {
    for c in &i.commands {
        apply(p, c).unwrap();
    }
}

#[test]
fn reads_channels_patterns_and_the_playlist() {
    let dir = tmp("song");
    let bytes = song(&dir);
    let opts = ImportOptions {
        base_dir: Some(dir.clone()),
        ..Default::default()
    };
    let import = import(&Project::default(), &bytes, &opts).unwrap();
    assert_eq!(import.version.as_deref(), Some("20.8.4.2576"));
    assert_eq!(import.name.as_deref(), Some("Night Drive"));
    assert_eq!(import.tempo_bpm, Some(128.5));
    assert_eq!(import.plugins, ["3x Osc"]);
    let mut p = Project::default();
    run_all(&mut p, &import);
    assert_eq!(p.name, "Night Drive");
    assert_eq!(p.tempo_bpm, 128.5);
    assert_eq!(p.time_signature, (3, 4));

    let names: Vec<_> = p.tracks.iter().map(|t| (t.name.as_str(), t.kind)).collect();
    assert_eq!(
        names,
        [
            ("Bass", TrackKind::Instrument),
            ("Kick", TrackKind::Instrument),
            ("Loop", TrackKind::Audio),
        ]
    );
    assert_eq!(p.tracks[0].color, "#e0a030", "the channel's colour");
    let clips_of = |name: &str| {
        let t = p.tracks.iter().find(|t| t.name == name).unwrap().id;
        let mut c: Vec<_> = p.clips.iter().filter(|c| c.track == t).collect();
        c.sort_by(|a, b| a.start.total_cmp(&b.start));
        c
    };
    let notes = |c: &studio_core::Clip| match &c.content {
        studio_core::ClipContent::Midi { notes } => notes
            .iter()
            .map(|n| (n.pitch, n.start, n.length))
            .collect::<Vec<_>>(),
        _ => panic!("not MIDI"),
    };
    let bass = clips_of("Bass");
    assert_eq!(
        bass.iter()
            .map(|c| (c.start, c.length, c.name.as_str()))
            .collect::<Vec<_>>(),
        [
            (0.0, 4.0, "Groove"),
            (4.0, 2.0, "Groove"),
            (4.0, 4.0, "Chords")
        ]
    );
    assert_eq!(notes(bass[0]), [(36, 0.0, 0.5), (43, 1.0, 0.5)]);
    // The second item starts one beat into the pattern.
    assert_eq!(notes(bass[1]), [(43, 0.0, 0.5)]);
    assert_eq!(notes(bass[2]).len(), 3);
    let kick = clips_of("Kick");
    // Step notes are a sixteenth long; velocity 128 is full.
    assert_eq!(notes(kick[0]), [(60, 0.0, 0.25), (60, 2.0, 0.25)]);
    let studio_core::ClipContent::Midi { notes: kn } = &kick[0].content else {
        panic!()
    };
    assert!((kn[1].velocity - 0.5).abs() < 1e-6);
    let lp = clips_of("Loop");
    assert_eq!((lp[0].start, lp[0].length), (0.0, 8.0));
    let studio_core::ClipContent::Audio { source, .. } = &lp[0].content else {
        panic!()
    };
    assert_eq!(Path::new(source), dir.join("loop.wav"));

    let m: Vec<_> = p
        .markers
        .iter()
        .map(|m| (m.beat, m.name.as_str()))
        .collect();
    assert_eq!(m, [(0.0, "Intro"), (4.0, "Drop")]);
    let w = import.warnings.join("\n");
    for expect in [
        "2 arrangements",
        "3x Osc",
        "1 automation clip",
        "mixer",
        "time signature changes",
    ] {
        assert!(w.contains(expect), "no warning about {expect}: {w}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn into_a_project_adds_tracks_only() {
    let dir = tmp("into");
    let bytes = song(&dir);
    let mut p = Project::default();
    apply(&mut p, &Command::SetTempo { bpm: 90.0 }).unwrap();
    let opts = ImportOptions {
        at: 8.0,
        base_dir: Some(dir.clone()),
        ..Default::default()
    };
    let import = import(&p, &bytes, &opts).unwrap();
    run_all(&mut p, &import);
    assert_eq!(p.tempo_bpm, 90.0);
    assert!(p.markers.is_empty());
    assert_eq!(
        p.clips.iter().map(|c| c.start).fold(f64::MAX, f64::min),
        8.0
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn patterns_without_a_playlist_are_laid_out() {
    let mut w = Writer::default();
    w.ascii(VERSION, "9.0.0").word(TEMPO_COARSE, 140);
    w.word(PATTERN_NEW, 1)
        .data(PATTERN_NOTES, &note(0, 0, 96, 60, 100));
    w.word(PATTERN_NEW, 2)
        .data(PATTERN_NOTES, &note(0, 0, 96, 62, 100));
    // Old files write ASCII text.
    w.word(CHANNEL_NEW, 0).ascii(PLUGIN_NAME, "Lead");
    let import = import(
        &Project::default(),
        &w.finish(96),
        &ImportOptions::default(),
    )
    .unwrap();
    assert_eq!(import.tempo_bpm, Some(140.0));
    let mut p = Project::default();
    run_all(&mut p, &import);
    assert_eq!(p.tracks[0].name, "Lead");
    let starts: Vec<_> = p.clips.iter().map(|c| (c.start, c.length)).collect();
    assert_eq!(starts, [(0.0, 4.0), (4.0, 4.0)]);
    assert!(import
        .warnings
        .iter()
        .any(|w| w.contains("one after another")));
}

#[test]
fn bad_files_are_errors() {
    let opts = ImportOptions::default();
    assert!(import(&Project::default(), b"RIFF....", &opts).is_err());
    let mut w = Writer::default();
    w.data(PATTERN_NOTES, &[1, 2, 3]);
    let mut bytes = w.finish(96);
    // Cut off inside the last event.
    bytes.truncate(bytes.len() - 1);
    let n = bytes.len() as u32 - 22 + 1;
    bytes[18..22].copy_from_slice(&n.to_le_bytes());
    assert!(import(&Project::default(), &bytes, &opts).is_err());
    assert!(import(&Project::default(), &Writer::default().finish(0), &opts).is_err());
}
