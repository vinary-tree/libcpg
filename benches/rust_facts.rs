//! How long the compiler-fact pipeline takes on the scale fixture.
//!
//! `tests/fixtures/rust-facts/scale.rs` holds 123 function bodies; its
//! fact file is 224 KiB and carries 844 place uses, 970 storage and drop
//! events, 242 calls and 366 variable types. Each benchmark is one step a
//! caller runs per file. Results and method:
//! `docs/components/rust-facts/performance.md`.

use criterion::{black_box, criterion_group, criterion_main, Criterion, Throughput};
use libcpg::rustfacts::{
    borrow_check_with_all_facts, ingest_published, ingest_published_uses, join_call_resolutions,
    join_local_types, join_place_uses, join_sites, join_variable_lifetimes, IngestPolicy,
    UseIngestPolicy, UseWireLimits,
};
use libcpg::{CodePropertyGraph, CpgBuilder, CpgNodeKind, Language, NodeId, TreeSitterCpgBuilder};

const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/scale.rs";
const SOURCE: &str = include_str!("../tests/fixtures/rust-facts/scale.rs");
const FILE: &[u8] = include_bytes!("../tests/fixtures/rust-facts/scale.use.complete");

/// The digest of the driver that published the fixture.
fn worker_digest() -> [u8; 32] {
    let hex = include_str!("../tests/fixtures/rust-facts/worker.sha256").trim();
    let mut digest = [0_u8; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * index..2 * index + 2], 16)
            .expect("the digest file is 64 hexadecimal digits");
    }
    digest
}

fn graph() -> CodePropertyGraph {
    TreeSitterCpgBuilder::new()
        .build(SOURCE, Language::Rust)
        .expect("the fixture parses")
        .with_source_code(SOURCE)
}

fn pipeline(criterion: &mut Criterion) {
    let policy = UseIngestPolicy {
        expected_worker_sha256: worker_digest(),
        limits: UseWireLimits::local_test(),
    };
    let site_policy = IngestPolicy {
        expected_worker_sha256: worker_digest(),
        limits: UseWireLimits::local_test().uses.base,
    };
    let ingest = || {
        ingest_published_uses(FILE, SOURCE.as_bytes(), LABEL, &policy)
            .expect("the committed scale fixture is a valid published file")
    };
    let cpg = graph();
    let facts = ingest();
    let uses = join_place_uses(&cpg, &facts).expect("the facts describe this source");
    let site_facts = ingest_published(FILE, SOURCE.as_bytes(), LABEL, &site_policy)
        .expect("a place-use file is also a valid site file");
    let sites = join_sites(&cpg, &site_facts).expect("the facts describe this source");
    let functions: Vec<NodeId> = cpg
        .nodes()
        .filter(|node| {
            matches!(&node.kind, CpgNodeKind::Function { signature }
                if signature.name.starts_with("wide_"))
        })
        .map(|node| node.id)
        .collect();

    let mut group = criterion.benchmark_group("rust_facts_scale");
    group.throughput(Throughput::Bytes(FILE.len() as u64));
    group.bench_function("build_graph", |bencher| bencher.iter(|| black_box(graph())));
    group.bench_function("ingest", |bencher| bencher.iter(|| black_box(ingest())));
    group.bench_function("join_place_uses", |bencher| {
        bencher.iter(|| black_box(join_place_uses(&cpg, &facts)))
    });
    group.bench_function("join_call_resolutions", |bencher| {
        bencher.iter(|| black_box(join_call_resolutions(&cpg, &facts)))
    });
    group.bench_function("join_local_types", |bencher| {
        bencher.iter(|| black_box(join_local_types(&cpg, &facts)))
    });
    group.bench_function("join_variable_lifetimes", |bencher| {
        bencher.iter(|| black_box(join_variable_lifetimes(&cpg, &facts)))
    });
    group.bench_function("refined_borrow_check_120_functions", |bencher| {
        bencher.iter(|| {
            for &function in &functions {
                black_box(
                    borrow_check_with_all_facts(&cpg, function, &sites, &uses)
                        .expect("the joins describe this source"),
                );
            }
        })
    });
    group.finish();
}

criterion_group!(benches, pipeline);
criterion_main!(benches);
