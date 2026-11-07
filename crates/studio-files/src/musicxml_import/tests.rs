use super::*;
use crate::musicxml;
use std::io::Write;
use studio_core::ClipContent;

const SCORE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">
<score-partwise version="4.0">
  <work><work-title>Little Tune</work-title></work>
  <identification><encoding><software>MuseScore 4.4.2</software></encoding></identification>
  <part-list>
    <score-part id="P1"><part-name>Flute</part-name></score-part>
    <score-part id="P2"><part-name>Piano</part-name></score-part>
  </part-list>
  <part id="P1">
    <!-- A pickup of one quarter. -->
    <measure number="0" implicit="yes">
      <attributes><divisions>2</divisions><key><fifths>-4</fifths><mode>minor</mode></key><time><beats>3</beats><beat-type>4</beat-type></time></attributes>
      <direction><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>96</per-minute></metronome></direction-type><sound tempo="96"/></direction>
      <direction><direction-type><dynamics><f/></dynamics></direction-type></direction>
      <note><pitch><step>G</step><octave>4</octave></pitch><duration>2</duration><voice>1</voice><type>quarter</type></note>
    </measure>
    <measure number="1">
      <direction><direction-type><rehearsal>A</rehearsal></direction-type></direction>
      <note><grace/><pitch><step>B</step><octave>4</octave></pitch><voice>1</voice><type>eighth</type></note>
      <note><pitch><step>C</step><alter>1</alter><octave>5</octave></pitch><duration>4</duration><tie type="start"/><voice>1</voice><type>half</type></note>
      <note><pitch><step>C</step><alter>1</alter><octave>5</octave></pitch><duration>2</duration><tie type="stop"/><tie type="start"/><voice>1</voice><type>quarter</type></note>
    </measure>
    <measure number="2">
      <direction><direction-type><dynamics><pp/></dynamics></direction-type><sound tempo="120"/></direction>
      <note><pitch><step>C</step><alter>1</alter><octave>5</octave></pitch><duration>2</duration><tie type="stop"/><voice>1</voice><type>quarter</type></note>
      <note><rest/><duration>2</duration><voice>1</voice><type>quarter</type></note>
      <note><pitch><step>B</step><alter>-1</alter><octave>4</octave></pitch><duration>2</duration><voice>1</voice><type>quarter</type></note>
    </measure>
  </part>
  <part id="P2">
    <measure number="0" implicit="yes">
      <attributes><divisions>4</divisions><time><beats>3</beats><beat-type>4</beat-type></time></attributes>
      <note><rest/><duration>4</duration><voice>1</voice></note>
    </measure>
    <measure number="1">
      <note><pitch><step>C</step><octave>4</octave></pitch><duration>12</duration><voice>1</voice><type>half</type><dot/></note>
      <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>12</duration><voice>1</voice></note>
      <note><chord/><pitch><step>G</step><octave>4</octave></pitch><duration>12</duration><voice>1</voice></note>
      <backup><duration>12</duration></backup>
      <note><pitch><step>C</step><octave>3</octave></pitch><duration>4</duration><voice>2</voice></note>
      <forward><duration>4</duration></forward>
      <note><pitch><step>G</step><octave>2</octave></pitch><duration>4</duration><voice>2</voice></note>
    </measure>
    <measure number="2">
      <note><unpitched><display-step>C</display-step><display-octave>5</display-octave></unpitched><duration>12</duration><voice>1</voice></note>
    </measure>
  </part>
</score-partwise>
"#;

fn run_all(p: &mut Project, i: &Import) {
    for c in &i.commands {
        apply(p, c).unwrap();
    }
}

fn notes_of(p: &Project, track: &str) -> Vec<(u8, f64, f64, f32)> {
    let t = p.tracks.iter().find(|t| t.name == track).unwrap().id;
    let mut out = Vec::new();
    for c in p.clips.iter().filter(|c| c.track == t) {
        if let ClipContent::Midi { notes } = &c.content {
            out.extend(
                notes
                    .iter()
                    .map(|n| (n.pitch, c.start + n.start, n.length, n.velocity)),
            );
        }
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    out
}

#[test]
fn reads_a_score() {
    let import = import(
        &Project::default(),
        SCORE.as_bytes(),
        &ImportOptions::default(),
    )
    .unwrap();
    assert_eq!(import.name.as_deref(), Some("Little Tune"));
    assert_eq!(import.application.as_deref(), Some("MuseScore 4.4.2"));
    assert_eq!(import.tempo_bpm, Some(96.0));
    assert_eq!(import.tracks, 2);
    assert!(import.warnings.iter().any(|w| w.contains("1 grace note")));
    let mut p = Project::default();
    run_all(&mut p, &import);
    assert_eq!(p.name, "Little Tune");
    assert_eq!(p.time_signature, (3, 4));
    assert_eq!(p.info.key, "F minor");
    assert_eq!(p.tempo_bpm, 96.0);
    // The pickup is one beat, so bar 2 starts at beat 4.
    assert_eq!(p.tempo_changes.len(), 1);
    assert_eq!(
        (p.tempo_changes[0].beat, p.tempo_changes[0].bpm),
        (4.0, 120.0)
    );
    assert_eq!(p.markers.len(), 1);
    assert_eq!((p.markers[0].beat, p.markers[0].name.as_str()), (1.0, "A"));

    let flute = notes_of(&p, "Flute");
    // G4 pickup (forte), C#5 tied over three notes (2 + 1 + 1 beats), Bb4 (pianissimo).
    let pitches: Vec<_> = flute.iter().map(|n| (n.0, n.1, n.2)).collect();
    assert_eq!(pitches, [(67, 0.0, 1.0), (73, 1.0, 4.0), (70, 6.0, 1.0)]);
    assert!((flute[0].3 - 0.75).abs() < 1e-6 && (flute[2].3 - 0.3).abs() < 1e-6);

    // A chord, and a second voice after a backup, with a forward gap; unpitched notes skipped.
    let piano: Vec<_> = notes_of(&p, "Piano")
        .iter()
        .map(|n| (n.0, n.1, n.2))
        .collect();
    assert_eq!(
        piano,
        [
            (48, 1.0, 1.0),
            (60, 1.0, 3.0),
            (64, 1.0, 3.0),
            (67, 1.0, 3.0),
            (43, 3.0, 1.0)
        ]
    );
}

#[test]
fn reads_what_the_exporter_writes() {
    let mut src = Project::default();
    let t = apply(
        &mut src,
        &Command::AddTrack {
            name: "Keys".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        },
    )
    .unwrap()
    .created[0];
    let c = apply(
        &mut src,
        &Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 8.0,
            name: None,
        },
    )
    .unwrap()
    .created[0];
    let notes = vec![
        NoteSpec {
            pitch: 60,
            start: 0.0,
            length: 1.5,
            velocity: 0.8,
        },
        NoteSpec {
            pitch: 64,
            start: 0.0,
            length: 1.5,
            velocity: 0.8,
        },
        NoteSpec {
            pitch: 66,
            start: 3.0,
            length: 2.0,
            velocity: 0.8,
        }, // across the barline
        NoteSpec {
            pitch: 48,
            start: 0.0,
            length: 8.0,
            velocity: 0.8,
        }, // a second voice
    ];
    apply(&mut src, &Command::AddNotes { clip: c, notes }).unwrap();
    let (xml, _) = musicxml::export(&src, &musicxml::ExportOptions::default());
    let import = import(
        &Project::default(),
        xml.as_bytes(),
        &ImportOptions::default(),
    )
    .unwrap();
    let mut p = Project::default();
    run_all(&mut p, &import);
    let got: Vec<_> = notes_of(&p, "Keys")
        .iter()
        .map(|n| (n.0, n.1, n.2))
        .collect();
    assert_eq!(
        got,
        [
            (48, 0.0, 8.0),
            (60, 0.0, 1.5),
            (64, 0.0, 1.5),
            (66, 3.0, 2.0)
        ]
    );
}

#[test]
fn compressed_mxl_and_bad_input() {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("META-INF/container.xml", o).unwrap();
    z.write_all(br#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="score/tune.musicxml"/></rootfiles></container>"#).unwrap();
    z.start_file("score/tune.musicxml", o).unwrap();
    z.write_all(SCORE.as_bytes()).unwrap();
    let mxl = z.finish().unwrap().into_inner();
    let into = ImportOptions {
        at: 8.0,
        instrument: Some(String::new()),
        ..Default::default()
    };
    let mut p = Project::default();
    apply(&mut p, &Command::SetTempo { bpm: 70.0 }).unwrap();
    let import = import(&p, &mxl, &into).unwrap();
    run_all(&mut p, &import);
    assert_eq!(p.tempo_bpm, 70.0, "into a project: tracks only");
    assert!(p.tracks.iter().all(|t| t.instrument.is_none()));
    assert_eq!(notes_of(&p, "Flute")[0].1, 8.0);

    let opts = ImportOptions::default();
    assert!(super::import(&Project::default(), b"<score-timewise/>", &opts).is_err());
    assert!(super::import(&Project::default(), b"<html/>", &opts).is_err());
    assert!(super::import(&Project::default(), b"<score-partwise>", &opts).is_err());
    assert!(super::import(&Project::default(), b"PK\x03\x04junk", &opts).is_err());
}
