//! Refines an ownership check with compiler-derived Copy/Move facts.
//!
//! Run with:
//!
//! ```sh
//! cargo run --example rust_facts_refine --features rust-facts,lang-rust
//! ```
//!
//! The fact file under `tests/fixtures/rust-facts/` was published by the
//! pinned driver for `copy_move.rs`. In an application the caller runs the
//! driver, hashes the driver executable, and passes the three byte strings in.

use libcpg::rustfacts::{
    borrow_check_with_facts, ingest_published, join_sites, IngestPolicy, WireLimits,
};
use libcpg::{borrow_check, CpgBuilder, CpgNodeKind, Language, TreeSitterCpgBuilder};

const SOURCE: &str = include_str!("../tests/fixtures/rust-facts/copy_move.rs");
const FACT_FILE: &[u8] = include_bytes!("../tests/fixtures/rust-facts/copy_move.complete");
const WORKER_SHA256_HEX: &str = include_str!("../tests/fixtures/rust-facts/worker.sha256");
/// The label the driver recorded: the canonical path of the file it compiled.
const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/copy_move.rs";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Read the fact file. Nothing is returned unless the receipt, the
    //    canonical decoding and every row are accepted for this exact source.
    let mut expected_worker_sha256 = [0_u8; 32];
    let hex = WORKER_SHA256_HEX.trim();
    for (index, byte) in expected_worker_sha256.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * index..2 * index + 2], 16)?;
    }
    let policy = IngestPolicy {
        expected_worker_sha256,
        limits: WireLimits::local_test(),
    };
    let facts = ingest_published(FACT_FILE, SOURCE.as_bytes(), LABEL, &policy)?;

    // 2. Build the graph and attach the source text it was built from, so
    //    the join can confirm the facts describe that text.
    let cpg = TreeSitterCpgBuilder::new()
        .build(SOURCE, Language::Rust)?
        .with_source_code(SOURCE);

    // 3. Pair each compiler fact with the graph node for the same use.
    let join = join_sites(&cpg, &facts)?;
    println!(
        "{} facts matched, {} compiler-only, {} source-only",
        join.matched().len(),
        join.compiler_only().len(),
        join.source_only().len()
    );

    // 4. Compare the source-only check with the refined one.
    for function in cpg.functions() {
        let CpgNodeKind::Function { signature } = &function.kind else {
            continue;
        };
        let before = borrow_check(&cpg, function.id)?;
        let after = borrow_check_with_facts(&cpg, function.id, &join)?;
        println!(
            "{}: {} finding(s) from syntax, {} after {} compiler Copy fact(s)",
            signature.name,
            before.len(),
            after.violations().len(),
            after.applied().len()
        );
    }
    Ok(())
}
