//! The whole stress project through the renderer: `cargo bench -p studio-bench --bench renderer`.

use criterion::{criterion_group, criterion_main, Criterion};
use studio_bench::*;

fn renderer(c: &mut Criterion) {
    let project = stress_project();
    let mut g = c.benchmark_group("renderer");
    g.sample_size(10);
    g.bench_function("stress_1s", |b| {
        b.iter(|| {
            let mut r = renderer_for(&project);
            time_render(&mut r, &project, 1.0)
        })
    });
    g.bench_function("syncer_prepare", |b| {
        let mut sy = studio_engine::Syncer::new(SAMPLE_RATE);
        b.iter(|| sy.prepare(&project))
    });
    g.finish();
}

criterion_group!(benches, renderer);
criterion_main!(benches);
