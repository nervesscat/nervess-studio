use super::*;
use studio_core::{apply, Command, NoteSpec};

fn project(ts: (u8, u8), notes: &[(u8, f64, f64)]) -> Project {
    let mut p = Project::default();
    apply(
        &mut p,
        &Command::SetProjectName {
            name: "Étude <1>".into(),
        },
    )
    .unwrap();
    apply(
        &mut p,
        &Command::SetTimeSignature {
            numerator: ts.0,
            denominator: ts.1,
        },
    )
    .unwrap();
    let t = apply(
        &mut p,
        &Command::AddTrack {
            name: "Piano".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        },
    )
    .unwrap()
    .created[0];
    let c = apply(
        &mut p,
        &Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 64.0,
            name: None,
        },
    )
    .unwrap()
    .created[0];
    let notes = notes
        .iter()
        .map(|&(pitch, start, length)| NoteSpec {
            pitch,
            start,
            length,
            velocity: 0.8,
        })
        .collect();
    apply(&mut p, &Command::AddNotes { clip: c, notes }).unwrap();
    p
}

/// Every voice of every measure adds up to the bar; returns the document.
fn check(xml: &str) -> roxmltree::Document<'_> {
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .unwrap();
    let root = doc.root_element();
    assert_eq!(root.tag_name().name(), "score-partwise");
    let mut bar = 0u64;
    for part in root.children().filter(|c| c.has_tag_name("part")) {
        for m in part.children().filter(|c| c.has_tag_name("measure")) {
            if let Some(a) = m.children().find(|c| c.has_tag_name("attributes")) {
                let get = |n: &str| {
                    a.descendants()
                        .find(|d| d.has_tag_name(n))
                        .and_then(|d| d.text())
                        .map(|t| t.parse::<u64>().unwrap())
                };
                let divisions = get("divisions").unwrap();
                bar = get("beats").unwrap() * 4 * divisions / get("beat-type").unwrap();
            }
            let mut per_voice: std::collections::BTreeMap<String, u64> = Default::default();
            for n in m.children().filter(|c| c.has_tag_name("note")) {
                if n.children().any(|c| c.has_tag_name("chord")) {
                    continue;
                }
                let d: u64 = n
                    .children()
                    .find(|c| c.has_tag_name("duration"))
                    .unwrap()
                    .text()
                    .unwrap()
                    .parse()
                    .unwrap();
                let v = n
                    .children()
                    .find(|c| c.has_tag_name("voice"))
                    .unwrap()
                    .text()
                    .unwrap()
                    .to_string();
                *per_voice.entry(v).or_default() += d;
            }
            for (v, total) in per_voice {
                assert_eq!(total, bar, "measure {:?} voice {v}", m.attribute("number"));
            }
        }
    }
    doc
}

fn pitched<'a>(doc: &'a roxmltree::Document) -> Vec<roxmltree::Node<'a, 'a>> {
    doc.descendants()
        .filter(|n| n.has_tag_name("note") && n.children().any(|c| c.has_tag_name("pitch")))
        .collect()
}

fn child_text<'a>(n: roxmltree::Node<'a, 'a>, name: &str) -> Option<&'a str> {
    n.descendants()
        .find(|c| c.has_tag_name(name))
        .and_then(|c| c.text())
}

#[test]
fn a_melody_in_four_four() {
    // C4 quarter, D#4 dotted eighth + E4 sixteenth, a half-note chord.
    let p = project(
        (4, 4),
        &[
            (60, 0.0, 1.0),
            (63, 1.0, 0.75),
            (64, 1.75, 0.25),
            (67, 2.0, 2.0),
            (72, 2.0, 2.0),
        ],
    );
    let (xml, report) = export(&p, &ExportOptions::default());
    assert_eq!((report.parts, report.measures, report.notes), (1, 1, 5));
    let doc = check(&xml);
    assert!(xml.contains("<work-title>Étude &lt;1&gt;</work-title>"));
    assert!(xml.contains("<part-name>Piano</part-name>"));
    assert!(xml.contains("<per-minute>120</per-minute>"));
    let notes = pitched(&doc);
    let desc: Vec<_> = notes
        .iter()
        .map(|n| {
            (
                child_text(*n, "step").unwrap(),
                child_text(*n, "alter").unwrap_or("0"),
                child_text(*n, "octave").unwrap(),
                child_text(*n, "type").unwrap(),
                n.children().any(|c| c.has_tag_name("dot")),
                n.children().any(|c| c.has_tag_name("chord")),
            )
        })
        .collect();
    assert_eq!(
        desc,
        [
            ("C", "0", "4", "quarter", false, false),
            ("D", "1", "4", "eighth", true, false),
            ("E", "0", "4", "16th", false, false),
            ("G", "0", "4", "half", false, false),
            ("C", "0", "5", "half", false, true),
        ]
    );
    assert!(xml.contains("<clef><sign>G</sign><line>2</line></clef>"));
}

#[test]
fn notes_across_barlines_are_tied_and_bars_fill_with_rests() {
    // A whole note starting on beat 3 of a 3/4 bar: 1 + 3 beats, tied; then an empty bar.
    let p = project((3, 4), &[(48, 2.0, 4.0), (50, 9.0, 1.0)]);
    let (xml, report) = export(&p, &ExportOptions::default());
    assert_eq!(report.measures, 4);
    let doc = check(&xml);
    let notes = pitched(&doc);
    let ties: Vec<Vec<&str>> = notes
        .iter()
        .map(|n| {
            n.children()
                .filter(|c| c.has_tag_name("tie"))
                .map(|c| c.attribute("type").unwrap())
                .collect()
        })
        .collect();
    assert_eq!(ties, [vec!["start"], vec!["stop"], vec![]]);
    assert!(xml.contains("<clef><sign>F</sign><line>4</line></clef>"));
    assert!(xml.contains("<rest measure=\"yes\"/>"), "{xml}");
}

#[test]
fn overlapping_notes_get_voices() {
    // A long note under a run: two voices, each filling the bar.
    let p = project((4, 4), &[(60, 0.0, 4.0), (72, 0.0, 1.0), (74, 1.0, 1.0)]);
    let (xml, _) = export(&p, &ExportOptions::default());
    let doc = check(&xml);
    assert!(xml.contains("<backup>"));
    let voices: std::collections::BTreeSet<&str> = pitched(&doc)
        .iter()
        .map(|n| child_text(*n, "voice").unwrap())
        .collect();
    assert_eq!(voices.len(), 2);
}

#[test]
fn compound_and_odd_meters_and_markers() {
    let mut p = project((7, 8), &[(60, 0.0, 0.5), (62, 3.5, 0.5)]);
    apply(
        &mut p,
        &Command::AddMarker {
            beat: 3.5,
            name: Some("B".into()),
            color: None,
        },
    )
    .unwrap();
    apply(
        &mut p,
        &Command::AddTempoChange {
            beat: 3.5,
            bpm: 90.0,
        },
    )
    .unwrap();
    let (xml, report) = export(&p, &ExportOptions::default());
    assert_eq!(report.measures, 2);
    check(&xml);
    assert!(xml.contains("<beats>7</beats><beat-type>8</beat-type>"));
    assert!(xml.contains("<rehearsal>B</rehearsal>"));
    assert!(xml.contains("<per-minute>90</per-minute>"));
    // Off-grid notes snap: a triplet eighth on a sixteenth grid.
    let q = project((4, 4), &[(60, 1.0 / 3.0, 1.0 / 3.0)]);
    check(&export(&q, &ExportOptions::default()).0);
    let fine = ExportOptions {
        grid: 8,
        ..Default::default()
    };
    check(&export(&q, &fine).0);
}

#[test]
fn an_empty_project_is_one_empty_bar_and_files_are_written() {
    let p = Project::default();
    let (xml, report) = export(&p, &ExportOptions::default());
    assert_eq!((report.parts, report.measures), (0, 1));
    check(&xml);
    let dir = std::env::temp_dir().join(format!("nervess-musicxml-{}", std::process::id()));
    let file = dir.join("score.musicxml");
    let p = project((4, 4), &[(60, 0.0, 1.0)]);
    export_file(&p, &ExportOptions::default(), &file).unwrap();
    assert!(std::fs::read_to_string(&file)
        .unwrap()
        .contains("score-partwise"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn compressed_mxl() {
    use std::io::Read;
    let p = project((4, 4), &[(60, 0.0, 1.0)]);
    let (bytes, report) = export_mxl(&p, &ExportOptions::default()).unwrap();
    assert_eq!(report.notes, 1);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    // The mimetype comes first and is stored, as the format asks.
    {
        let mut first = zip.by_index(0).unwrap();
        assert_eq!(first.name().unwrap(), "mimetype");
        assert_eq!(first.compression(), zip::CompressionMethod::Stored);
        let mut s = String::new();
        first.read_to_string(&mut s).unwrap();
        assert_eq!(s, "application/vnd.recordare.musicxml");
    }
    let mut container = String::new();
    zip.by_name("META-INF/container.xml")
        .unwrap()
        .read_to_string(&mut container)
        .unwrap();
    assert!(container.contains("full-path=\"score.musicxml\""));
    let mut score = String::new();
    zip.by_name("score.musicxml")
        .unwrap()
        .read_to_string(&mut score)
        .unwrap();
    check(&score);

    let dir = std::env::temp_dir().join(format!("nervess-mxl-{}", std::process::id()));
    let file = dir.join("score.MXL");
    export_file(&p, &ExportOptions::default(), &file).unwrap();
    assert_eq!(&std::fs::read(&file).unwrap()[..2], b"PK");
    let _ = std::fs::remove_dir_all(&dir);
}
