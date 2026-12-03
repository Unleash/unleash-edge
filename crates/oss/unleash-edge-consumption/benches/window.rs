//! The baseline isn't keyed by token, so its spread scenario spreads over
//! polling intervals instead, which lands requests on many buckets (and
//! DashMap shards) the same way.

use std::hint::black_box;
use std::sync::Barrier;
use std::thread;
use std::time::{Duration, Instant};

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use ulid::Ulid;
use unleash_edge_consumption::TokenKey;
use unleash_edge_consumption::bench::{Counter, OpenWindow};
use unleash_edge_types::metrics::instance_data::EdgeInstanceData;

const SPREAD_KEYS: usize = 2_000;
const SCENARIOS: [(usize, &str, usize); 4] = [
    (1, "hot", 1),
    (8, "hot", 1),
    (1, "spread", SPREAD_KEYS),
    (8, "spread", SPREAD_KEYS),
];

fn run_concurrently(threads: usize, per_thread: u64, count: impl Fn(usize) + Sync) -> Duration {
    let barrier = Barrier::new(threads + 1);
    thread::scope(|scope| {
        for t in 0..threads {
            let (barrier, count) = (&barrier, &count);
            scope.spawn(move || {
                barrier.wait();
                for i in 0..per_thread as usize {
                    count(i.wrapping_add(t * 7));
                }
            });
        }
        barrier.wait();
        let started = Instant::now();
        // Leaving the scope joins every thread.
        started
    })
    .elapsed()
}

fn count_per_request(c: &mut Criterion) {
    let mut group = c.benchmark_group("count_per_request");

    for (threads, keys, key_count) in SCENARIOS {
        group.throughput(Throughput::Elements(threads as u64));
        let scenario = format!("{threads}_threads/{keys}");

        let window = OpenWindow::default();
        let tokens: Vec<TokenKey> = (0..key_count)
            .map(|n| TokenKey::from_v1_secret(&format!("*:production.secret-{n}")))
            .collect();
        let counter = Counter::features(None);
        group.bench_function(BenchmarkId::new("OpenWindow::count", &scenario), |b| {
            b.iter_custom(|iters| {
                run_concurrently(threads, iters, |i| {
                    window.count(black_box(&tokens[i % key_count]), counter)
                })
            })
        });

        let instance_data = EdgeInstanceData::new("bench", &Ulid::nil(), None);
        let intervals: Vec<Option<u64>> = (0..key_count as u64).map(|n| Some(n * 1_800)).collect();
        group.bench_function(
            BenchmarkId::new(
                "EdgeInstanceData::observe_connection_consumption",
                &scenario,
            ),
            |b| {
                b.iter_custom(|iters| {
                    run_concurrently(threads, iters, |i| {
                        instance_data.observe_connection_consumption(
                            black_box("/api/client/features"),
                            intervals[i % key_count],
                        )
                    })
                })
            },
        );
    }

    group.finish();
}

criterion_group!(benches, count_per_request);
criterion_main!(benches);
