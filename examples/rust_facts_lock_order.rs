//! Lock-order deadlock candidates in Rust source, from compiler facts.
//!
//! Run with:
//!
//! ```sh
//! cargo run --example rust_facts_lock_order --features rust-facts,lang-rust
//! ```
//!
//! The fact file under `tests/fixtures/rust-facts/` was published by the
//! pinned driver for `locks.rs` with `--publish-use`. In an application
//! the caller runs the driver, hashes the driver executable, and passes
//! the three byte strings in.

use libcpg::rustfacts::{
    guards_stored_across_suspensions, ingest_published_uses, join_call_resolutions,
    join_lock_acquisitions, join_stored_variables, lock_order_with_facts, UseIngestPolicy,
    UseWireLimits,
};
use libcpg::{
    communication_deadlocks, CodePropertyGraph, CpgBuilder, DeadlockWitness, Language, NodeId,
    TreeSitterCpgBuilder,
};

const SOURCE: &str = include_str!("../tests/fixtures/rust-facts/locks.rs");
const FACT_FILE: &[u8] = include_bytes!("../tests/fixtures/rust-facts/locks.use.complete");
const WORKER_SHA256_HEX: &str = include_str!("../tests/fixtures/rust-facts/worker.sha256");
/// The label the driver recorded: the canonical path of the file it compiled.
const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/locks.rs";

/// The first line of a node's source text.
fn text(cpg: &CodePropertyGraph, node: NodeId) -> &'static str {
    let range = cpg.node(node).expect("a node of the graph").range;
    SOURCE[range.start as usize..range.end as usize]
        .lines()
        .next()
        .unwrap_or_default()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut expected_worker_sha256 = [0_u8; 32];
    let hex = WORKER_SHA256_HEX.trim();
    for (index, byte) in expected_worker_sha256.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * index..2 * index + 2], 16)?;
    }
    let policy = UseIngestPolicy {
        expected_worker_sha256,
        limits: UseWireLimits::local_test(),
    };
    let facts = ingest_published_uses(FACT_FILE, SOURCE.as_bytes(), LABEL, &policy)?;
    let cpg = TreeSitterCpgBuilder::new()
        .build(SOURCE, Language::Rust)?
        .with_source_code(SOURCE);

    // Without facts the analysis has nothing to read on Rust.
    println!(
        "from syntax alone: {} findings",
        communication_deadlocks(&cpg).len()
    );

    // 1. Attach the compiler's lock acquisitions and call resolutions.
    let locks = join_lock_acquisitions(&cpg, &facts)?;
    let calls = join_call_resolutions(&cpg, &facts)?;
    println!(
        "{} acquisitions attached, {} not",
        locks.matched().len(),
        locks.compiler_only().len()
    );

    // 2. Order the locks.
    let report = lock_order_with_facts(&cpg, &facts, &locks, &calls)?;
    if !report.reported() {
        println!("this fact file does not report locks");
        return Ok(());
    }
    for finding in report.findings() {
        let locks: Vec<&str> = finding
            .resources
            .iter()
            .map(|lock| text(&cpg, *lock))
            .collect();
        println!("lock-order cycle over {locks:?}");
        for witness in &finding.witnesses {
            if let DeadlockWitness::LockOrder {
                holder,
                held_site,
                acquired_site,
                ..
            } = *witness
            {
                println!(
                    "  in `{}`: `{}` is taken while `{}` is held",
                    text(&cpg, holder),
                    text(&cpg, acquired_site),
                    text(&cpg, held_site),
                );
            }
        }
    }
    for (fact, reason) in report.not_ordered() {
        let lock = &facts.lock_acquisitions()[*fact];
        println!(
            "not ordered ({reason:?}): `{}`",
            &SOURCE[lock.call_start..lock.call_end]
        );
    }

    // 3. Guards an async body keeps while it is suspended.
    let stored = join_stored_variables(&cpg, &facts)?;
    for kept in guards_stored_across_suspensions(&locks, &stored, &facts)? {
        println!(
            "the guard `{}` of `{}` is held across an await",
            text(&cpg, kept.guard),
            text(&cpg, kept.call)
        );
    }
    Ok(())
}
