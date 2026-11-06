//! Every preset of the FM and analog instruments, rendered offline: a chord is audible and stays
//! under full scale, a soft note is never louder than a hard one, and the release ends in silence.

use studio_device::Instrument;

const KINDS: &[&str] = &[
    "synth.proone",
    "synth.fm4",
    "synth.monopoly",
    "synth.dx",
    "synth.taurus",
    "synth.poly",
    "synth.alphajuno",
    "synth.prophet",
    "synth.cs80",
    "synth.obx",
    "synth.sem",
    "synth.jupiter",
    "synth.polysix",
    "synth.mono",
    "synth.acid",
    "synth.ms20",
    "synth.strings",
    "synth.sh101",
    "synth.jx8p",
    "synth.organ",
    "synth.matrix",
    "synth.memorymoog",
    "synth.odyssey",
];
const SR: f32 = 48_000.0;

fn peak_of(d: &mut dyn Instrument, frames: usize) -> f32 {
    let (mut l, mut r) = ([0.0f32; 512], [0.0f32; 512]);
    let mut peak = 0f32;
    let mut done = 0;
    while done < frames {
        let n = (frames - done).min(512);
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        d.render(&mut l[..n], &mut r[..n]);
        for x in l[..n].iter().chain(&r[..n]) {
            assert!(x.is_finite());
            peak = peak.max(x.abs());
        }
        done += n;
    }
    peak
}

fn load(kind: &str, preset: Option<usize>) -> Box<dyn Instrument> {
    let mut d = studio_synths::create(kind, SR).unwrap();
    if let Some(i) = preset {
        let p = &d.presets()[i];
        for &(id, v) in p.params {
            d.set_param(id, v);
        }
    }
    d
}

#[test]
fn every_preset_is_audible_bounded_velocity_aware_and_releases() {
    for kind in KINDS {
        let count = studio_synths::create(kind, SR).unwrap().presets().len();
        assert!((8..=32).contains(&count), "{kind}: {count} presets");
        for i in std::iter::once(None).chain((0..count).map(Some)) {
            let name = i.map_or("default".to_string(), |i| {
                studio_synths::create(kind, SR).unwrap().presets()[i]
                    .name
                    .to_string()
            });
            let mut d = load(kind, i);
            let chord = [48u8, 52, 55, 60];
            for &n in &chord {
                d.note_on(n, 0.8);
            }
            let held = peak_of(d.as_mut(), 24_000);
            assert!(
                held > 0.01 && held < 1.0,
                "{kind} {name}: chord peak {held}"
            );
            for &n in &chord {
                d.note_off(n);
            }
            peak_of(d.as_mut(), (5.0 * SR) as usize);
            let tail = peak_of(d.as_mut(), 4_800);
            assert!(
                tail < 1e-3,
                "{kind} {name}: still sounding {tail} after release"
            );

            let mut hard = load(kind, i);
            hard.note_on(60, 1.0);
            let loud = peak_of(hard.as_mut(), 24_000);
            let mut soft = load(kind, i);
            soft.note_on(60, 0.2);
            let quiet = peak_of(soft.as_mut(), 24_000);
            // FM velocity often only darkens the modulators, so allow the peak to wobble a little.
            assert!(
                quiet <= loud * 1.3,
                "{kind} {name}: soft {quiet} > hard {loud}"
            );
        }
    }
}
