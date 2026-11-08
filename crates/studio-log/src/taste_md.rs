//! The taste profile as markdown: what an agent (or the human) reads before a session.

use crate::taste::{DeviceTaste, Fates, NoteRange, RoleTaste, Stats, TasteProfile};
use std::fmt::Write;

/// The whole profile, short enough to read at the start of a session.
pub fn to_markdown(p: &TasteProfile) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# Taste profile\n");
    let sp = &p.span;
    if sp.entries == 0 {
        s.push_str("Nothing logged yet: no taste to go on.\n");
        return s;
    }
    let _ = writeln!(
        s,
        "Learnt from {} actions ({} by the human, {} by agents) over {} sessions, {} to {}; {} projects as left.{}\n",
        sp.entries,
        sp.human_actions,
        sp.agent_actions,
        sp.sessions,
        date(sp.first_ms),
        date(sp.last_ms),
        sp.projects,
        if sp.drift > 0 {
            format!(" ({} commands could not be replayed: figures are approximate.)", sp.drift)
        } else {
            String::new()
        }
    );

    in_short(&mut s, p);

    s.push_str("## Tempo and time\n\n");
    match &p.tempo {
        Some(t) => line(&mut s, format!("Tempo: {}", stats(t, " BPM"))),
        None => line(&mut s, "Tempo: no projects yet".into()),
    }
    if !p.time_signatures.is_empty() {
        line(
            &mut s,
            format!("Time signatures: {}", counts(&p.time_signatures)),
        );
    }

    let n = &p.notes;
    if n.notes > 0 {
        s.push_str("\n## Notes and key\n\n");
        if let (Some(lo), Some(hi), Some(pitch)) = (&n.lowest, &n.highest, &n.pitch) {
            line(
                &mut s,
                format!(
                    "Range {lo} to {hi}, centred on {} ({} notes)",
                    crate::taste::note_name(pitch.median.round() as u8),
                    n.notes
                ),
            );
        }
        if let Some(v) = &n.velocity {
            line(&mut s, format!("Velocity: {}", stats(v, "")));
        }
        if let Some(l) = &n.length_beats {
            line(&mut s, format!("Note length: {}", stats(l, " beats")));
        }
        if let Some(k) = &n.overall_key {
            line(
                &mut s,
                format!(
                    "Key overall: {} (fit {}, {} of note time in the scale)",
                    k.name,
                    num(k.confidence),
                    pct(k.in_key)
                ),
            );
        }
        if !n.keys.is_empty() {
            line(&mut s, format!("Keys of projects: {}", counts(&n.keys)));
        }
        if !n.scales.is_empty() {
            line(&mut s, format!("Scales of projects: {}", counts(&n.scales)));
        }
        for r in n.by_instrument.iter().take(8) {
            if let Some(range) = note_range(r) {
                line(&mut s, format!("On `{}`: {range}", r.name));
            }
        }
    }

    if !p.roles.is_empty() {
        s.push_str("\n## Parts\n\n");
        for r in &p.roles {
            line(&mut s, role_markdown(r));
        }
    }

    let used: Vec<&DeviceTaste> = p.devices.iter().filter(|d| d.added > 0).collect();
    if !used.is_empty() {
        s.push_str("\n## Devices\n\n");
        s.push_str(
            "| kind | added (human/agent) | kept | removed | undone | kept | lately | last |\n",
        );
        s.push_str("|---|---|---|---|---|---|---|---|\n");
        for d in &used {
            let _ = writeln!(
                s,
                "| `{}` | {} ({}/{}) | {} | {} | {} | {} | {} | {} |",
                d.kind,
                d.added,
                d.added_by_human,
                d.added_by_agent,
                d.kept,
                d.removed,
                d.undone,
                pct(d.kept_ratio),
                pct(d.recent_kept_ratio),
                date(d.last_used_ms)
            );
        }
        s.push('\n');
        for d in &p.devices {
            let detail = device_detail(d);
            if !detail.is_empty() {
                let _ = writeln!(s, "- `{}`: {detail}", d.kind);
            }
        }
    }

    let m = &p.mix;
    if m.tracks > 0 {
        s.push_str("\n## Mix\n\n");
        if let Some(v) = &m.track_volume_db {
            line(&mut s, format!("Track levels: {}", stats(v, " dB")));
        }
        line(
            &mut s,
            format!(
                "Panned off centre: {} of {} tracks",
                pct(m.panned_share),
                m.tracks
            ),
        );
        if let Some(fx) = &m.effects_per_track {
            line(&mut s, format!("Effects per track: {}", stats(fx, "")));
        }
        if !m.chains.is_empty() {
            line(&mut s, format!("Track chains: {}", code_counts(&m.chains)));
        }
        if let Some(v) = &m.master_volume_db {
            line(&mut s, format!("Master: {}", stats(v, " dB")));
        }
        if !m.master_chains.is_empty() {
            line(
                &mut s,
                format!("Master chains: {}", code_counts(&m.master_chains)),
            );
        }
    }

    if !p.agents.is_empty() {
        s.push_str("\n## Agent edits\n\n");
        s.push_str(
            "| agent | steps | kept | adjusted | reverted | undone | accepted | lately | last |\n",
        );
        s.push_str("|---|---|---|---|---|---|---|---|---|\n");
        for a in &p.agents {
            let f = &a.fates;
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                a.agent,
                f.steps,
                f.kept,
                f.adjusted,
                f.reverted,
                f.undone,
                pct(a.acceptance),
                pct(a.recent_acceptance),
                date(a.last_ms)
            );
        }
        let mut rejected: Vec<(&str, &str, &Fates)> = p
            .agents
            .iter()
            .flat_map(|a| {
                a.by_command
                    .iter()
                    .map(|(c, f)| (a.agent.as_str(), c.as_str(), f))
            })
            .filter(|(_, _, f)| f.reverted + f.undone > 0)
            .collect();
        rejected.sort_by_key(|(_, _, f)| std::cmp::Reverse(f.reverted + f.undone));
        if !rejected.is_empty() {
            s.push('\n');
            for (agent, c, f) in rejected.iter().take(8) {
                line(
                    &mut s,
                    format!(
                        "{agent}'s `{c}`: {} of {} reverted or undone",
                        f.reverted + f.undone,
                        f.steps
                    ),
                );
            }
        }
        if !p.adjustments.is_empty() {
            s.push_str("\nAgents' values the human changes afterwards:\n\n");
            for h in p.adjustments.iter().take(8) {
                let way = match h.direction.as_str() {
                    "down" => "turns them down".to_owned(),
                    "up" => "turns them up".to_owned(),
                    _ => "changes them either way".to_owned(),
                };
                line(
                    &mut s,
                    format!(
                        "`{}`: {way}, {} → {} lately ({}×)",
                        h.key,
                        num(h.from.recent),
                        num(h.to.recent),
                        h.count
                    ),
                );
            }
        }
    }

    if !p.feedback.is_empty() {
        s.push_str("\n## What the human said\n\n");
        for f in p.feedback.iter().rev().take(15) {
            let mut tags: Vec<&str> = Vec::new();
            tags.extend(f.sentiment.as_deref());
            tags.extend(f.about.as_deref());
            let tags = if tags.is_empty() {
                String::new()
            } else {
                format!(" ({})", tags.join(", "))
            };
            let _ = writeln!(s, "- {}: \"{}\"{tags}", date(f.at_ms), f.text);
        }
    }

    if !sp.human_commands.is_empty() || !sp.human_events.is_empty() {
        s.push_str("\n## Habits\n\n");
        if !sp.human_commands.is_empty() {
            line(
                &mut s,
                format!(
                    "Edits most: {}",
                    counts(&sp.human_commands[..sp.human_commands.len().min(8)])
                ),
            );
        }
        if !sp.human_events.is_empty() {
            line(
                &mut s,
                format!(
                    "Also: {}",
                    counts(&sp.human_events[..sp.human_events.len().min(8)])
                ),
            );
        }
    }
    s
}

/// One device kind: how it fared and where its parameters settled.
pub fn device_markdown(d: &DeviceTaste) -> String {
    let mut s = format!(
        "`{}`: added {} times ({} by the human, {} by agents); kept {}, removed {}, undone {} ({} kept).",
        d.kind,
        d.added,
        d.added_by_human,
        d.added_by_agent,
        d.kept,
        d.removed,
        d.undone,
        pct(d.kept_ratio)
    );
    let detail = device_detail(d);
    if !detail.is_empty() {
        s.push(' ');
        s.push_str(&detail);
    }
    s
}

fn device_detail(d: &DeviceTaste) -> String {
    let mut parts = Vec::new();
    let settled: Vec<String> = d
        .params
        .iter()
        .filter_map(|(name, p)| {
            p.settled
                .as_ref()
                .map(|st| format!("{name} ≈ {} ({}{})", num(st.median), range(st), lately(st)))
        })
        .collect();
    if !settled.is_empty() {
        parts.push(format!("settles at {}", settled.join(", ")));
    }
    let mut tweaked: Vec<(&String, usize)> = d
        .params
        .iter()
        .filter(|(_, p)| p.human_tweaks > 0)
        .map(|(n, p)| (n, p.human_tweaks))
        .collect();
    tweaked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    if !tweaked.is_empty() {
        let t: Vec<String> = tweaked
            .iter()
            .take(5)
            .map(|(n, c)| format!("{n} ({c})"))
            .collect();
        parts.push(format!("the human turns {}", t.join(", ")));
    }
    let kept: Vec<&str> = d
        .presets
        .iter()
        .filter(|p| p.kept > 0)
        .map(|p| p.name.as_str())
        .collect();
    if !kept.is_empty() {
        parts.push(format!("presets kept: {}", kept.join(", ")));
    }
    let dropped: Vec<&str> = d
        .presets
        .iter()
        .filter(|p| p.removed > 0 && p.kept == 0)
        .map(|p| p.name.as_str())
        .collect();
    if !dropped.is_empty() {
        parts.push(format!("presets dropped: {}", dropped.join(", ")));
    }
    if parts.is_empty() {
        return String::new();
    }
    let mut out = parts.join("; ");
    out.push('.');
    out
}

/// `E1 to G2, centred on A1 (120 notes), velocity 0.8`.
fn note_range(r: &NoteRange) -> Option<String> {
    let (lo, hi, pitch) = (r.lowest.as_ref()?, r.highest.as_ref()?, r.pitch.as_ref()?);
    let mut out = format!(
        "{lo} to {hi}, centred on {} ({} notes)",
        crate::taste::note_name(pitch.recent.round().clamp(0.0, 127.0) as u8),
        r.notes
    );
    if let Some(v) = &r.velocity {
        let _ = write!(out, ", velocity ≈ {}", num(v.recent));
    }
    Some(out)
}

/// One part: `bass` (3 tracks): `synth.mono` ×2; chains `fx.eq` ×1; level -6 dB; E1 to G2.
pub fn role_markdown(r: &RoleTaste) -> String {
    let mut parts = vec![format!(
        "**{}** ({} track{})",
        r.role,
        r.tracks,
        if r.tracks == 1 { "" } else { "s" }
    )];
    if !r.instruments.is_empty() {
        parts.push(format!("on {}", code_counts(&r.instruments)));
    }
    if !r.chains.is_empty() {
        parts.push(format!("chains {}", code_counts(&r.chains)));
    }
    if let Some(v) = &r.volume_db {
        parts.push(format!("level {}", stats(v, " dB")));
    }
    if let Some(range) = note_range(&r.notes) {
        parts.push(range);
    }
    parts.join("; ")
}

/// The few things to act on first: where to start and what to stay away from, the same picks
/// `suggest_from_taste` makes for a new project.
fn in_short(s: &mut String, p: &TasteProfile) {
    let sg = crate::suggest::suggest(p, &crate::suggest::Request::default());
    let mut start: Vec<String> = Vec::new();
    if let Some(t) = &sg.project.tempo_bpm {
        start.push(format!("{} BPM", num(t.value)));
    }
    if let Some(k) = &sg.project.key {
        start.push(k.name.clone());
    }
    let instruments: Vec<String> = sg
        .instruments
        .iter()
        // Not one the human also tends to throw out: that would say two things at once.
        .filter(|i| sg.avoid.iter().all(|a| a.what != i.name))
        .map(|i| format!("`{}`", i.name))
        .collect();
    if !instruments.is_empty() {
        start.push(instruments.join(", "));
    }
    if start.is_empty() && sg.avoid.is_empty() {
        return;
    }
    s.push_str("## In short\n\n");
    if !start.is_empty() {
        line(s, format!("Start from: {}", start.join("; ")));
    }
    for a in sg.avoid.iter().take(5) {
        line(s, format!("Avoid `{}`: {}", a.what, a.why));
    }
    s.push('\n');
}

/// [`to_markdown`] with what the human set themselves: their pins first (under the summary),
/// what they told it to forget and since when it learns, so an agent reads their own word
/// before what was inferred. Pass the profile with the corrections applied.
pub fn to_markdown_corrected(p: &TasteProfile, c: &crate::corrections::Corrections) -> String {
    let md = to_markdown(p);
    if c.pins.is_empty() && c.forgotten.is_empty() && c.reset_at_ms.is_none() {
        return md;
    }
    let mut own = String::from("## The human's own word\n\n");
    for pin in &c.pins {
        let v = match &pin.value {
            serde_json::Value::String(w) => w.clone(),
            v => v.to_string(),
        };
        let note = pin
            .note
            .as_deref()
            .map(|n| format!(" (\"{n}\")"))
            .unwrap_or_default();
        line(
            &mut own,
            format!(
                "`{}` is pinned to **{v}**{note}: use it over anything below",
                pin.key
            ),
        );
    }
    if !c.forgotten.is_empty() {
        let keys: Vec<String> = c.forgotten.iter().map(|f| format!("`{}`", f.key)).collect();
        line(
            &mut own,
            format!("Forgotten, left out below: {}", keys.join(", ")),
        );
    }
    if let Some(t) = c.reset_at_ms {
        line(
            &mut own,
            format!("Learnt only from {} on (the human reset it)", date(t)),
        );
    }
    own.push('\n');
    // Under the title and the summary, before the first section of what was learnt.
    let at = md.match_indices("## ").map(|(i, _)| i).find(|&i| {
        (i == 0 || md.as_bytes()[i - 1] == b'\n') && !md[i..].starts_with("## In short")
    });
    match at {
        Some(i) => format!("{}{own}{}", &md[..i], &md[i..]),
        None => format!("{}\n\n{own}", md.trim_end()),
    }
}

fn line(s: &mut String, text: String) {
    let _ = writeln!(s, "- {text}");
}

fn stats(st: &Stats, unit: &str) -> String {
    if st.count == 1 || st.min == st.max {
        return format!("{}{unit}", num(st.median));
    }
    format!(
        "median {}{unit} ({}, {} values{})",
        num(st.median),
        range(st),
        st.count,
        lately(st)
    )
}

/// `; lately 0.4` when recent values sit elsewhere than the median of all of them.
fn lately(st: &Stats) -> String {
    let spread = (st.max - st.min).abs();
    if st.count < 2 || spread == 0.0 || (st.recent - st.median).abs() < 0.1 * spread {
        return String::new();
    }
    format!("; lately {}", num(st.recent))
}

fn range(st: &Stats) -> String {
    if st.min == st.max {
        num(st.min)
    } else {
        format!("{} to {}", num(st.min), num(st.max))
    }
}

fn counts(c: &[crate::taste::Count]) -> String {
    c.iter()
        .map(|c| format!("{} ×{}", c.name, c.count))
        .collect::<Vec<_>>()
        .join(", ")
}

fn code_counts(c: &[crate::taste::Count]) -> String {
    c.iter()
        .map(|c| format!("`{}` ×{}", c.name, c.count))
        .collect::<Vec<_>>()
        .join(", ")
}

fn pct(r: f64) -> String {
    format!("{:.0}%", r * 100.0)
}

/// A number with as many decimals as its size needs.
fn num(x: f64) -> String {
    let s = if x.abs() >= 100.0 {
        format!("{x:.0}")
    } else if x.abs() >= 10.0 {
        format!("{x:.1}")
    } else {
        format!("{x:.2}")
    };
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

/// Unix ms → `YYYY-MM-DD` (UTC).
fn date(ms: u64) -> String {
    let days = (ms / 86_400_000) as i64;
    // Civil from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::taste::{Count, ParamTaste, Span};

    #[test]
    fn the_humans_own_word_comes_before_what_was_learnt() {
        let p = TasteProfile {
            tempo: Stats::of(&[120.0]),
            ..Default::default()
        };
        let plain = to_markdown(&p);
        let none = crate::corrections::Corrections::default();
        assert_eq!(to_markdown_corrected(&p, &none), plain);
        let mut c = none.clone();
        c.pin("tempo", serde_json::json!(128), Some("club".into()), 1);
        c.forget("device:fx.chorus", 1);
        let md = to_markdown_corrected(&p, &c);
        let own = md.find("## The human's own word").unwrap();
        let learnt = md
            .match_indices("\n## ")
            .map(|(i, _)| i + 1)
            .find(|&i| i > own);
        assert!(learnt.is_none_or(|l| own < l), "{md}");
        assert!(md.find("## In short").is_none_or(|i| i < own), "{md}");
        assert!(md.contains("`tempo` is pinned to **128** (\"club\")"));
        assert!(md.contains("Forgotten, left out below: `device:fx.chorus`"));
    }

    #[test]
    fn numbers_and_dates_read_well() {
        assert_eq!(num(0.35), "0.35");
        assert_eq!(num(0.3), "0.3");
        assert_eq!(num(-6.0), "-6");
        assert_eq!(num(92.0), "92");
        assert_eq!(num(127.6), "128");
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_793_923_200_000), "2026-11-06");
    }

    #[test]
    fn profile_renders_its_sections() {
        let empty = to_markdown(&TasteProfile::default());
        assert!(empty.contains("Nothing logged yet"));
        let mut p = TasteProfile {
            span: Span {
                entries: 10,
                sessions: 1,
                human_actions: 8,
                agent_actions: 2,
                human_commands: vec![Count {
                    name: "set_param".into(),
                    count: 5,
                }],
                ..Default::default()
            },
            tempo: Stats::of(&[92.0, 96.0]),
            ..Default::default()
        };
        let mut d = DeviceTaste {
            kind: "synth.basic".into(),
            added: 2,
            added_by_human: 2,
            kept: 1,
            removed: 1,
            kept_ratio: 0.5,
            ..Default::default()
        };
        d.params.insert(
            "cutoff".into(),
            ParamTaste {
                settled: Stats::of(&[0.35]),
                human_tweaks: 4,
            },
        );
        p.devices.push(d);
        let md = to_markdown(&p);
        assert!(md.contains("median 94 BPM (92 to 96, 2 values)"), "{md}");
        assert!(
            md.contains("| `synth.basic` | 2 (2/0) | 1 | 1 | 0 | 50% |"),
            "{md}"
        );
        let mut recent = Stats::weighted(&[(0.2, 0.1), (0.25, 0.1), (0.8, 1.0)]).unwrap();
        assert!(
            stats(&recent, "").contains("lately 0.8"),
            "{}",
            stats(&recent, "")
        );
        recent.recent = recent.median;
        assert!(!stats(&recent, "").contains("lately"));
        assert!(md.contains("cutoff ≈ 0.35 (0.35)"), "{md}");
        assert!(md.contains("the human turns cutoff (4)"), "{md}");
        assert!(md.contains("Edits most: set_param ×5"), "{md}");
        assert!(device_markdown(&p.devices[0]).starts_with("`synth.basic`: added 2 times"));

        // The summary up top: where to start, what to stay away from.
        p.devices.push(DeviceTaste {
            kind: "fx.reverb".into(),
            added: 4,
            added_by_human: 4,
            removed: 4,
            ..Default::default()
        });
        let md = to_markdown(&p);
        let short = &md[md.find("## In short").expect("a summary")..md.find("## Tempo").unwrap()];
        assert!(short.contains("Start from: 94 BPM"), "{short}");
        assert!(
            !short.contains("Start from: 94 BPM; `synth.basic`"),
            "{short}"
        );
        assert!(short.contains("Avoid `fx.reverb`"), "{short}");
        assert!(!to_markdown(&TasteProfile::default()).contains("In short"));
    }
}
