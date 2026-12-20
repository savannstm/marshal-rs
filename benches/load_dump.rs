use criterion::{Criterion, criterion_group, criterion_main};
use marshal_rs::{dump, load};

mod common;
use common::build_fixture;
use std::hint::black_box;

fn bench_load(c: &mut Criterion) {
    let small = build_fixture(100);
    let large = build_fixture(5_000);

    let mut group = c.benchmark_group("load");
    group.bench_function("100 records", |b| {
        b.iter(|| black_box(load(black_box(&small)).unwrap()));
    });
    group.bench_function("5000 records", |b| {
        b.iter(|| black_box(load(black_box(&large)).unwrap()));
    });
    group.finish();
}

fn bench_dump(c: &mut Criterion) {
    let small = load(&build_fixture(100)).unwrap().into_owned();
    let large = load(&build_fixture(5_000)).unwrap().into_owned();

    let mut group = c.benchmark_group("dump");
    group.bench_function("100 records", |b| {
        b.iter(|| black_box(dump(black_box(&small))));
    });
    group.bench_function("5000 records", |b| {
        b.iter(|| black_box(dump(black_box(&large))));
    });
    group.finish();
}

fn bench_roundtrip(c: &mut Criterion) {
    let bytes = build_fixture(5_000);
    c.bench_function("roundtrip 5000 records", |b| {
        b.iter(|| {
            let arena = load(black_box(&bytes)).unwrap();
            black_box(dump(black_box(&arena)))
        });
    });
}

criterion_group!(benches, bench_load, bench_dump, bench_roundtrip);
criterion_main!(benches);
