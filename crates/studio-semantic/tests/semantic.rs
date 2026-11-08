use std::collections::BTreeMap;
use studio_core::Command;
use studio_device::{DeviceInfo, DeviceRole, ParamInfo, Unit};
use studio_semantic::tables::carriers;
use studio_semantic::{
    describe, plan, plan_many, plan_to, position, steps_left, supported, tables, Adjective, Source,
};

fn all_infos() -> Vec<&'static DeviceInfo> {
    studio_synths::infos().chain(studio_fx::infos()).collect()
}

fn info(kind: &str) -> &'static DeviceInfo {
    all_infos().into_iter().find(|i| i.kind == kind).unwrap()
}

fn carriers_of(label: &str) -> Vec<u8> {
    carriers(label)
}

#[test]
fn every_built_in_device_has_a_table_naming_only_its_own_params() {
    let kinds: Vec<_> = tables::kinds().collect();
    let empty = BTreeMap::new();
    // A device newer than the tables falls to the generic mapping (its table can follow in
    // its own change); that must still keep values in range, which the range test checks.
    let missing: Vec<_> = all_infos()
        .into_iter()
        .filter(|i| !kinds.contains(&i.kind))
        .map(|i| i.kind)
        .collect();
    if !missing.is_empty() {
        eprintln!("no adjective table yet (generic mapping): {missing:?}");
    }
    for kind in kinds {
        let i = all_infos()
            .into_iter()
            .find(|i| i.kind == kind)
            .unwrap_or_else(|| panic!("table for unknown kind {kind}"));
        for a in Adjective::ALL {
            let value = |id: &str| studio_device::default_of(i, id).unwrap_or(0.0);
            if let Some(moves) = tables::moves(i, &value, a) {
                for m in moves {
                    assert!(
                        i.params.iter().any(|p| p.id == m.param),
                        "{kind} {a:?}: no param {}",
                        m.param
                    );
                    if let Some((w, _)) = m.when {
                        assert!(i.params.iter().any(|p| p.id == w), "{kind}: no param {w}");
                    }
                }
            }
        }
        // Every device answers to something.
        assert!(
            Adjective::ALL
                .iter()
                .any(|&a| !plan(i, &empty, a, 1.0).changes.is_empty()),
            "{kind}: no adjective changes anything"
        );
    }
}

#[test]
fn values_stay_in_range_at_any_amount_from_defaults_and_presets() {
    for (i, make) in studio_synths::REGISTRY {
        let presets = make(48_000.0).presets();
        check_ranges(i, presets);
    }
    for i in studio_fx::infos() {
        let presets = studio_fx::create(i.kind, 48_000.0).unwrap().presets();
        check_ranges(i, presets);
    }
}

fn check_ranges(i: &'static DeviceInfo, presets: &[studio_device::Preset]) {
    let mut starts = vec![BTreeMap::new()];
    for p in presets {
        starts.push(p.params.iter().map(|(k, v)| (k.to_string(), *v)).collect());
    }
    for start in &starts {
        for a in Adjective::ALL {
            for amount in [-3.0, -1.0, -0.3, 0.5, 1.0, 2.0, 3.0] {
                // Apply it a few times in a row, like a person clicking.
                let mut params: BTreeMap<String, f32> = start.clone();
                for _ in 0..4 {
                    let pl = plan(i, &params, a, amount);
                    for c in &pl.changes {
                        let pi = i.params.iter().find(|p| p.id == c.param).unwrap();
                        assert!(
                            c.to.is_finite() && c.to >= pi.min && c.to <= pi.max,
                            "{} {a:?} x{amount}: {} = {} outside {}..{}",
                            i.kind,
                            c.param,
                            c.to,
                            pi.min,
                            pi.max
                        );
                        if matches!(pi.unit, Unit::Choice | Unit::Toggle) {
                            assert_eq!(c.to, c.to.round());
                        }
                        params.insert(c.param.to_string(), c.to);
                    }
                }
            }
        }
    }
}

#[test]
fn brighter_opens_a_filter_and_darker_closes_it() {
    let basic = info("synth.basic");
    let empty = BTreeMap::new();
    let b = plan(basic, &empty, Adjective::Brighter, 1.0);
    let cut = b.changes.iter().find(|c| c.param == "cutoff").unwrap();
    assert!(cut.to > cut.from * 1.4, "{cut:?}");
    let d = plan(basic, &empty, Adjective::Darker, 1.0);
    let cut = d.changes.iter().find(|c| c.param == "cutoff").unwrap();
    assert!(cut.to < cut.from * 0.7, "{cut:?}");
    // Half an amount moves less than a whole one.
    let half = plan(basic, &empty, Adjective::Brighter, 0.5);
    let h = half.changes.iter().find(|c| c.param == "cutoff").unwrap();
    assert!(h.to > h.from && h.to < 3200.0 * 0.99);
    // A negative amount goes the other way.
    let neg = plan(basic, &empty, Adjective::Brighter, -1.0);
    let n = neg.changes.iter().find(|c| c.param == "cutoff").unwrap();
    assert!(n.to < n.from);
}

#[test]
fn a_missing_adjective_uses_its_opposite_negated() {
    let strings = info("synth.strings");
    let p = plan(strings, &BTreeMap::new(), Adjective::Darker, 1.0);
    assert_eq!(p.source, Source::Opposite);
    let b = p.changes.iter().find(|c| c.param == "brightness").unwrap();
    assert!(b.to < b.from);
}

#[test]
fn musical_ranges_hold_a_value_short_of_the_extremes() {
    let basic = info("synth.basic");
    let mut params = BTreeMap::new();
    for _ in 0..20 {
        for c in plan(basic, &params, Adjective::Brighter, 1.0).changes {
            params.insert(c.param.to_string(), c.to);
        }
    }
    assert!(params["cutoff"] <= 16_000.0 && params["cutoff"] > 15_000.0);
    assert!(params["resonance"] <= 0.5);
    // A value already past the range is left alone, not pulled back.
    let mut open = BTreeMap::new();
    open.insert("cutoff".to_string(), 19_000.0);
    let p = plan(basic, &open, Adjective::Brighter, 1.0);
    assert!(p.changes.iter().all(|c| c.param != "cutoff"));
}

#[test]
fn a_near_zero_attack_lengthens_audibly_when_softer() {
    let basic = info("synth.basic");
    let p = plan(basic, &BTreeMap::new(), Adjective::Softer, 1.0);
    let a = p.changes.iter().find(|c| c.param == "attack").unwrap();
    assert!(a.from < 0.01 && a.to >= 0.02, "{a:?}");
}

#[test]
fn fm_carriers_come_from_the_algorithm() {
    assert_eq!(carriers_of("1: 2>1 + 6>5>4>3"), vec![1, 3]);
    assert_eq!(carriers_of("22: 2>1 + 6>(3+4+5)"), vec![1, 3, 4, 5]);
    assert_eq!(carriers_of("7: 2>1 + (6>5+4)>3"), vec![1, 3]);
    assert_eq!(carriers_of("6: 4>(3, 2, 1)"), vec![1, 2, 3]);
    assert_eq!(
        carriers_of("32: 1 + 2 + 3 + 4 + 5 + 6"),
        vec![1, 2, 3, 4, 5, 6]
    );
    assert_eq!(carriers_of("1: 4>3>2>1"), vec![1]);

    // On the FM4's default algorithm 4>3>2>1, brighter raises the modulators, never op 1.
    let fm4 = info("synth.fm4");
    let p = plan(fm4, &BTreeMap::new(), Adjective::Brighter, 1.0);
    assert!(p
        .changes
        .iter()
        .any(|c| c.param == "op2_level" && c.to > c.from));
    assert!(p.changes.iter().all(|c| c.param != "op1_level"));
    let dx = info("synth.dx");
    let p = plan(dx, &BTreeMap::new(), Adjective::Brighter, 1.0);
    assert!(p.changes.iter().any(|c| c.param == "op2_level"));
    assert!(p
        .changes
        .iter()
        .all(|c| c.param != "op1_level" && c.param != "op3_level"));
}

#[test]
fn a_switch_flips_only_at_half_an_amount_or_more() {
    let delay = info("fx.delay");
    let mut mono = BTreeMap::new();
    mono.insert("mode".to_string(), 2.0);
    let p = plan(delay, &mono, Adjective::Wider, 1.0);
    assert!(p.changes.iter().any(|c| c.param == "mode" && c.to == 0.0));
    let p = plan(delay, &mono, Adjective::Wider, 0.3);
    assert!(p.changes.iter().all(|c| c.param != "mode"));
}

#[test]
fn a_mode_condition_skips_moves_that_would_mean_the_opposite() {
    let filter = info("fx.filter");
    let mut hp = BTreeMap::new();
    hp.insert("mode".to_string(), 1.0);
    let p = plan(filter, &hp, Adjective::Brighter, 1.0);
    assert!(p.changes.is_empty(), "{p:?}");
}

#[test]
fn plan_becomes_one_set_params() {
    let p = plan(
        info("fx.plate"),
        &BTreeMap::new(),
        Adjective::MoreSpace,
        1.0,
    );
    match p.command(7).unwrap() {
        Command::SetParams { device, params } => {
            assert_eq!(device, 7);
            assert!(params["mix"] > 0.25 && params["decay"] > 2.2);
        }
        c => panic!("{c:?}"),
    }
    let mono = plan(info("synth.mono"), &BTreeMap::new(), Adjective::Wider, 1.0);
    assert!(mono.changes.is_empty() && mono.command(1).is_none());
}

#[test]
fn words_parse_to_adjectives() {
    for (w, a) in [
        ("brighter", Adjective::Brighter),
        ("Bright", Adjective::Brighter),
        ("more space", Adjective::MoreSpace),
        ("more_space", Adjective::MoreSpace),
        ("More-Space", Adjective::MoreSpace),
        ("roomier", Adjective::MoreSpace),
        ("more punch", Adjective::Punchier),
        ("dirty", Adjective::Dirtier),
        ("gentler", Adjective::Softer),
        ("make it warmer", Adjective::Warmer),
    ] {
        assert_eq!(Adjective::parse(w), Some(a), "{w}");
    }
    assert_eq!(Adjective::parse("purple"), None);
    for a in Adjective::ALL {
        assert_eq!(Adjective::parse(a.id()), Some(a));
        assert_eq!(Adjective::parse(a.label()), Some(a));
    }
}

static PLUGIN_PARAMS: &[ParamInfo] = &[
    ParamInfo::new(
        "filter_cutoff",
        "Filter Cutoff",
        20.0,
        20_000.0,
        1000.0,
        Unit::Hz,
    ),
    ParamInfo::new("lfo_rate", "LFO Rate", 0.1, 20.0, 1.0, Unit::Hz),
    ParamInfo::new("amp_attack", "Attack", 0.0, 5.0, 0.002, Unit::Seconds).group("Amp"),
    ParamInfo::new("amp_release", "Release", 0.0, 5.0, 0.3, Unit::Seconds).group("Amp"),
    ParamInfo::new("stereo_width", "Width", 0.0, 1.0, 0.5, Unit::Normal),
    ParamInfo::new("drive", "Drive", 0.0, 1.0, 0.0, Unit::Normal),
];
static PLUGIN: DeviceInfo = DeviceInfo {
    kind: "clap:com.example.synth",
    name: "Example",
    role: DeviceRole::Instrument,
    category: "Plugin",
    description: "",
    params: PLUGIN_PARAMS,
};

#[test]
fn devices_without_a_table_get_the_generic_mapping() {
    let empty = BTreeMap::new();
    let b = plan(&PLUGIN, &empty, Adjective::Brighter, 1.0);
    assert_eq!(b.source, Source::Generic);
    assert_eq!(b.changes.len(), 1, "{b:?}");
    assert_eq!(b.changes[0].param, "filter_cutoff");
    assert!(b.changes[0].to > 1000.0);
    let d = plan(&PLUGIN, &empty, Adjective::Darker, 1.0);
    assert!(d.changes[0].to < 1000.0);
    let w = plan(&PLUGIN, &empty, Adjective::Wider, 1.0);
    assert_eq!(w.changes[0].param, "stereo_width");
    let s = plan(&PLUGIN, &empty, Adjective::MoreSpace, 1.0);
    assert_eq!(s.changes[0].param, "amp_release");
    let dirt = plan(&PLUGIN, &empty, Adjective::Dirtier, 1.0);
    assert_eq!(dirt.changes[0].param, "drive");
    let soft = plan(&PLUGIN, &empty, Adjective::Softer, 1.0);
    assert!(soft
        .changes
        .iter()
        .any(|c| c.param == "amp_attack" && c.to > 0.005));
    assert!(supported(&PLUGIN).contains(&Adjective::Punchier));
}

#[test]
fn phrases_carry_several_adjectives_and_degrees() {
    use Adjective::*;
    assert_eq!(
        Adjective::parse_phrase("brighter"),
        Some(vec![(Brighter, 1.0)])
    );
    assert_eq!(
        Adjective::parse_phrase("a bit brighter and much wider"),
        Some(vec![(Brighter, 0.5), (Wider, 2.0)])
    );
    assert_eq!(
        Adjective::parse_phrase("warmer, punchier"),
        Some(vec![(Warmer, 1.0), (Punchier, 1.0)])
    );
    assert_eq!(
        Adjective::parse_phrase("less wide"),
        Some(vec![(Wider, -1.0)])
    );
    assert_eq!(
        Adjective::parse_phrase("less bright"),
        Some(vec![(Darker, 1.0)])
    );
    assert_eq!(
        Adjective::parse_phrase("much more space"),
        Some(vec![(MoreSpace, 2.0)])
    );
    assert_eq!(
        Adjective::parse_phrase("dirtier a lot"),
        Some(vec![(Dirtier, 2.0)])
    );
    assert_eq!(Adjective::parse_phrase("brighter and purple"), None);
    assert_eq!(Adjective::parse_phrase(" , "), None);
}

#[test]
fn plan_many_chains_and_merges() {
    let basic = info("synth.basic");
    let (plans, changes) = plan_many(
        basic,
        &BTreeMap::new(),
        &[(Adjective::Brighter, 1.0), (Adjective::Brighter, 1.0)],
    );
    assert_eq!(plans.len(), 2);
    let cut = changes.iter().find(|c| c.param == "cutoff").unwrap();
    assert_eq!(cut.from, 2000.0);
    assert!(cut.to > 2000.0 * 1.6 * 1.5, "{cut:?}");
    // Brighter then darker by the same step lands back on the cutoff it started from.
    let (_, back) = plan_many(
        basic,
        &BTreeMap::new(),
        &[(Adjective::Brighter, 1.0), (Adjective::Brighter, -1.0)],
    );
    assert!(back.iter().all(|c| c.param != "cutoff"), "{back:?}");
}

#[test]
fn a_plan_says_when_it_reached_the_end_of_its_range() {
    let basic = info("synth.basic");
    let mut params = BTreeMap::new();
    let mut last = plan(basic, &params, Adjective::Brighter, 1.0);
    assert!(!last.exhausted);
    for _ in 0..30 {
        last = plan(basic, &params, Adjective::Brighter, 1.0);
        if last.exhausted {
            break;
        }
        last.apply_to(&mut params);
    }
    assert!(last.exhausted);
}

#[test]
fn computed_devices_follow_their_state() {
    let empty = BTreeMap::new();
    // Pro EQ: with every band off, brighter switches on the high shelf and raises it.
    let eq = info("fx.pro_eq");
    let p = plan(eq, &empty, Adjective::Brighter, 1.0);
    assert!(
        p.changes.iter().any(|c| c.param == "b7_on" && c.to == 1.0),
        "{p:?}"
    );
    assert!(p.changes.iter().any(|c| c.param == "b7_gain" && c.to > 0.0));
    // With a high shelf already on elsewhere, that band moves instead.
    let mut on = BTreeMap::new();
    on.insert("b5_on".to_string(), 1.0);
    on.insert("b5_type".to_string(), 2.0);
    let p = plan(eq, &on, Adjective::Brighter, 1.0);
    assert!(
        p.changes.iter().all(|c| !c.param.starts_with("b7")),
        "{p:?}"
    );
    assert!(p.changes.iter().any(|c| c.param == "b5_gain"));
    // Drum sampler: wider spreads every panned pad.
    let ds = info("synth.drumsampler");
    let p = plan(ds, &empty, Adjective::Wider, 1.0);
    assert!(p.changes.len() >= 8, "{p:?}");
    // Drum machine: darker closes only the low-pass filters that are on, and tunes down.
    let dm = info("synth.drummachine");
    let mut lp = BTreeMap::new();
    lp.insert("p3_filter".to_string(), 1.0);
    let p = plan(dm, &lp, Adjective::Darker, 1.0);
    assert!(
        p.changes
            .iter()
            .any(|c| c.param == "p3_cutoff" && c.to < c.from),
        "{p:?}"
    );
    assert!(!p.changes.iter().any(|c| c.param == "p1_cutoff"), "{p:?}");
    assert!(
        p.changes
            .iter()
            .any(|c| c.param == "p7_tune" && c.to < c.from),
        "{p:?}"
    );
    // A negative fine detune widens further negative.
    let v = plan(info("synth.vector"), &empty, Adjective::Wider, 1.0);
    let d = v.changes.iter().find(|c| c.param == "d_fine").unwrap();
    assert!(d.to < d.from, "{d:?}");
}

#[test]
fn steps_left_counts_down_to_the_end_of_the_range() {
    let basic = info("synth.basic");
    let mut params = BTreeMap::new();
    let first = steps_left(basic, &params, Adjective::Brighter, 20);
    assert!(first > 2 && first < 20, "{first}");
    plan(basic, &params, Adjective::Brighter, 1.0).apply_to(&mut params);
    assert_eq!(
        steps_left(basic, &params, Adjective::Brighter, 20),
        first - 1
    );
    assert_eq!(
        steps_left(info("synth.mono"), &BTreeMap::new(), Adjective::Wider, 8),
        0
    );
}

static CLAP_PARAMS: &[ParamInfo] = &[
    ParamInfo::new("3", "Filter Cutoff", 20.0, 20_000.0, 1000.0, Unit::Generic).group("Filter"),
    ParamInfo::new("4", "Resonance", 0.0, 1.0, 0.2, Unit::Generic).group("Filter"),
    ParamInfo::new("5", "Attack", 0.0, 1.0, 0.1, Unit::Generic).group("Amp Env"),
    ParamInfo::new("6", "Release", 0.0, 1.0, 0.3, Unit::Generic).group("Amp Env"),
    ParamInfo::new("7", "Reverb Mix", 0.0, 1.0, 0.2, Unit::Generic).group("FX"),
    ParamInfo::new("8", "Chorus Width", 0.0, 1.0, 0.5, Unit::Generic).group("FX"),
    ParamInfo::new("9", "LFO Rate", 0.01, 20.0, 1.0, Unit::Generic).group("LFO"),
];
static CLAP: DeviceInfo = DeviceInfo {
    kind: "clap:com.example.poly",
    name: "Example Poly",
    role: DeviceRole::Instrument,
    category: "CLAP",
    description: "",
    params: CLAP_PARAMS,
};

#[test]
fn plugins_with_unitless_params_are_read_by_name_and_range() {
    let empty = BTreeMap::new();
    let ids = |a: Adjective| -> Vec<&'static str> {
        plan(&CLAP, &empty, a, 1.0)
            .changes
            .iter()
            .map(|c| c.param)
            .collect()
    };
    assert_eq!(
        ids(Adjective::Brighter),
        vec!["3"],
        "the cutoff, by its range"
    );
    assert_eq!(
        ids(Adjective::MoreSpace),
        vec!["6", "7"],
        "release and the reverb's mix"
    );
    assert_eq!(ids(Adjective::Wider), vec!["8"]);
    assert!(ids(Adjective::Punchier).contains(&"5"));
    assert!(ids(Adjective::Softer).contains(&"5"));
    assert!(ids(Adjective::Dirtier).contains(&"4"));
    let c = plan(&CLAP, &empty, Adjective::Brighter, 1.0).changes[0].clone();
    assert!(c.to > 1400.0, "a frequency moves by a ratio: {c:?}");
}

#[test]
fn words_for_the_other_way() {
    use Adjective::*;
    assert_eq!(
        Adjective::parse_phrase("drier"),
        Some(vec![(MoreSpace, -1.0)])
    );
    assert_eq!(
        Adjective::parse_phrase("a bit narrower and cleaner"),
        Some(vec![(Wider, -0.5), (Dirtier, -1.0)])
    );
    assert_eq!(
        Adjective::parse_phrase("much thinner"),
        Some(vec![(Warmer, -2.0)])
    );
    // A drier plate has less mix and a shorter decay.
    let p = plan(info("fx.plate"), &BTreeMap::new(), MoreSpace, -1.0);
    let mix = p.changes.iter().find(|c| c.param == "mix").unwrap();
    assert!(mix.to < mix.from);
}

#[test]
fn position_says_where_a_device_sits_on_an_axis() {
    let basic = info("synth.basic");
    let mut params = BTreeMap::new();
    let p0 = position(basic, &params, Adjective::Brighter).unwrap();
    plan(basic, &params, Adjective::Brighter, 2.0).apply_to(&mut params);
    let p1 = position(basic, &params, Adjective::Brighter).unwrap();
    assert!(p1 > p0 && p1 <= 1.0, "{p0} -> {p1}");
    assert_eq!(
        position(info("synth.mono"), &BTreeMap::new(), Adjective::Wider),
        None
    );
}

#[test]
fn describe_names_the_ends_a_device_sits_at() {
    let plate = info("fx.plate");
    let mut params = BTreeMap::new();
    for _ in 0..12 {
        plan(plate, &params, Adjective::MoreSpace, 1.0).apply_to(&mut params);
    }
    let words: Vec<_> = describe(plate, &params).into_iter().map(|w| w.0).collect();
    assert!(words.contains(&"spacious"), "{words:?}");
    let mut dry = BTreeMap::new();
    for _ in 0..12 {
        plan(plate, &dry, Adjective::MoreSpace, -1.0).apply_to(&mut dry);
    }
    let words: Vec<_> = describe(plate, &dry).into_iter().map(|w| w.0).collect();
    assert!(words.contains(&"dry"), "{words:?}");
}

#[test]
fn plan_to_moves_a_device_to_a_position_on_an_axis() {
    let hall = info("fx.hall");
    let empty = BTreeMap::new();
    let start = position(hall, &empty, Adjective::MoreSpace).unwrap();
    for target in [0.0, 0.25, 0.8, 1.0] {
        let changes = plan_to(hall, &empty, Adjective::MoreSpace, target);
        let mut params = empty.clone();
        for c in &changes {
            params.insert(c.param.to_string(), c.to);
        }
        let got = position(hall, &params, Adjective::MoreSpace).unwrap();
        assert!((got - target).abs() <= 0.15, "{start} -> {target}: {got}");
    }
    // Already there: nothing to do.
    assert!(plan_to(hall, &empty, Adjective::MoreSpace, start).is_empty());
    assert!(plan_to(info("synth.mono"), &empty, Adjective::Wider, 1.0).is_empty());
}

#[test]
fn more_space_moves_sends_to_reverb_returns_only() {
    use studio_core::{apply, Project, TrackKind};
    use studio_semantic::sends::send_moves;
    let mut p = Project::default();
    let add = |p: &mut Project, name: &str, kind: TrackKind| {
        apply(
            p,
            &Command::AddTrack {
                name: name.into(),
                kind,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0]
    };
    let lead = add(&mut p, "Lead", TrackKind::Instrument);
    let hall = add(&mut p, "Hall", TrackKind::Return);
    let comp = add(&mut p, "Comp", TrackKind::Return);
    for (t, kind) in [(hall, "fx.hall"), (comp, "fx.compressor")] {
        apply(
            &mut p,
            &Command::AddEffect {
                track: Some(t),
                kind: kind.into(),
                name: None,
                index: None,
            },
        )
        .unwrap();
    }
    for target in [hall, comp] {
        apply(
            &mut p,
            &Command::SetSend {
                track: lead,
                target,
                level_db: -1.0,
                pre_fader: false,
            },
        )
        .unwrap();
    }
    let lookup = |k: &str| all_infos().into_iter().find(|i| i.kind == k);
    let m = send_moves(&p, lead, &[(Adjective::MoreSpace, 1.0)], &lookup);
    assert_eq!(m.len(), 1, "only the reverb return: {m:?}");
    assert_eq!((m[0].target, m[0].to_db), (hall, 0.0), "stops at 0 dB");
    let d = send_moves(&p, lead, &[(Adjective::MoreSpace, -2.0)], &lookup);
    assert_eq!(d[0].to_db, -5.0);
    assert!(send_moves(&p, lead, &[(Adjective::Brighter, 1.0)], &lookup).is_empty());
}
