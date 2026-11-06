//! One second of every built-in device on its own: `cargo bench -p studio-bench --bench devices`.

use criterion::{criterion_group, criterion_main, Criterion};
use studio_bench::*;

fn devices(c: &mut Criterion) {
    let mut g = c.benchmark_group("instrument_1s");
    g.sample_size(10);
    for (info, make) in studio_synths::REGISTRY {
        g.bench_function(info.kind, |b| {
            b.iter(|| time_instrument(make(SAMPLE_RATE).as_mut(), 1.0))
        });
    }
    g.finish();
    let mut g = c.benchmark_group("effect_1s");
    g.sample_size(10);
    for (info, make) in studio_fx::REGISTRY {
        g.bench_function(info.kind, |b| {
            b.iter(|| time_effect(make(SAMPLE_RATE).as_mut(), 1.0))
        });
    }
    g.finish();
}

criterion_group!(benches, devices);
criterion_main!(benches);
