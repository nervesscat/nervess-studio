//! Hosts and the engine hand effects blocks of any size, from a single sample to thousands
//! (a loop wrap or a parameter change splits a block). With its parameters held still, an
//! effect must render the same sound whatever the block size.

const SR: f32 = 48_000.0;
const LEN: usize = 24_000;
/// Block sizes compared against 256.
const SIZES: &[usize] = &[1, 7, 64, 1_000, 4_096];

fn signal() -> (Vec<f32>, Vec<f32>) {
    let mut state = 0x1357_9BDFu32;
    (0..LEN)
        .map(|i| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let t = i as f32 / SR;
            let noise = (state as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let tone = (std::f32::consts::TAU * 196.0 * t).sin() * (-4.0 * (t % 0.25)).exp();
            let burst = if i % 6_000 < 300 { 0.4 * noise } else { 0.0 };
            (0.5 * tone + burst, 0.4 * tone - burst)
        })
        .unzip()
}

fn render(kind: &str, params: &[(&str, f32)], block: usize) -> (Vec<f32>, Vec<f32>) {
    let mut fx = studio_fx::create(kind, SR).unwrap();
    fx.set_tempo(120.0);
    for (id, v) in params {
        fx.set_param(id, *v);
    }
    fx.reset();
    let (mut l, mut r) = signal();
    for (cl, cr) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        fx.process(cl, cr);
    }
    (l, r)
}

#[test]
fn output_does_not_depend_on_the_block_size() {
    let mut problems = Vec::new();
    for info in studio_fx::infos() {
        let presets = studio_fx::create(info.kind, SR).unwrap().presets();
        let mut setups: Vec<(String, &[(&str, f32)])> = vec![("defaults".into(), &[])];
        setups.extend(presets.iter().map(|p| (format!("{:?}", p.name), p.params)));
        for (what, params) in setups {
            let (rl, rr) = render(info.kind, params, 256);
            let scale = rl.iter().chain(&rr).fold(1e-3f32, |m, x| m.max(x.abs()));
            for &block in SIZES {
                let (l, r) = render(info.kind, params, block);
                let diff = l
                    .iter()
                    .zip(&rl)
                    .chain(r.iter().zip(&rr))
                    .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
                if diff > 1e-3 * scale {
                    let first = l
                        .iter()
                        .zip(&rl)
                        .position(|(a, b)| (a - b).abs() > 1e-3 * scale);
                    problems.push(format!(
                        "{} {what}: blocks of {block} differ from 256 by {diff:.2e} \
                         (peak {scale:.2}, first at {first:?})",
                        info.kind
                    ));
                    break;
                }
            }
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
