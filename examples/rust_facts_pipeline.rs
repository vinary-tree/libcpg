//! The whole compiler-fact pipeline for one source file, as a consumer
//! runs it: ingest, report how completely the facts attach, refine the
//! ownership check, and ask what each call reaches.
//!
//! Run with:
//!
//! ```sh
//! cargo run --example rust_facts_pipeline --features rust-facts,lang-rust
//! ```
//!
//! The fact file under `tests/fixtures/rust-facts/` was published by the
//! pinned driver for `place_use.rs` with `--publish-use`. In an
//! application the caller runs the driver, hashes the driver executable,
//! and passes the three byte strings in.

use libcpg::rustfacts::{
    borrow_check_with_all_facts, ingest_published, ingest_published_uses, join_call_resolutions,
    join_place_uses, join_sites, reconcile, CallTargets, IngestPolicy, UseIngestPolicy,
    UseWireLimits,
};
use libcpg::{borrow_check, CpgBuilder, CpgNodeKind, Language, TreeSitterCpgBuilder};

const SOURCE: &str = include_str!("../tests/fixtures/rust-facts/place_use.rs");
const FACT_FILE: &[u8] = include_bytes!("../tests/fixtures/rust-facts/place_use.use.complete");
const WORKER_SHA256_HEX: &str = include_str!("../tests/fixtures/rust-facts/worker.sha256");
/// The label the driver recorded: the canonical path of the file it compiled.
const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/place_use.rs";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Decide which driver executable to trust and how large a file to
    //    accept. `local_test` is a small budget meant for examples.
    let mut expected_worker_sha256 = [0_u8; 32];
    let hex = WORKER_SHA256_HEX.trim();
    for (index, byte) in expected_worker_sha256.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * index..2 * index + 2], 16)?;
    }
    let limits = UseWireLimits::local_test();
    let policy = UseIngestPolicy {
        expected_worker_sha256,
        limits,
    };

    // 2. Read the fact file. Nothing is returned unless the receipt, the
    //    canonical decoding and every row are accepted for this exact
    //    source text and path.
    let facts = ingest_published_uses(FACT_FILE, SOURCE.as_bytes(), LABEL, &policy)?;
    // A place-use file extends a site file, so the whole-variable Copy and
    // Move rows are read from the same bytes.
    let site_policy = IngestPolicy {
        expected_worker_sha256,
        limits: limits.uses.base,
    };
    let site_facts = ingest_published(FACT_FILE, SOURCE.as_bytes(), LABEL, &site_policy)?;

    // 3. Build the graph and keep the source text with it, so each join
    //    can confirm the facts describe that text.
    let cpg = TreeSitterCpgBuilder::new()
        .build(SOURCE, Language::Rust)?
        .with_source_code(SOURCE);

    // 4. How completely do the facts attach to the graph?
    let report = reconcile(&cpg, &facts)?;
    println!(
        "{} of {} facts attached to a graph node",
        report.attached(),
        report.facts()
    );

    // 5. Refine the ownership check of every function.
    let sites = join_sites(&cpg, &site_facts)?;
    let uses = join_place_uses(&cpg, &facts)?;
    let (mut before, mut after, mut set_aside) = (0, 0, 0);
    for function in cpg.functions() {
        before += borrow_check(&cpg, function.id)?.len();
        let refined = borrow_check_with_all_facts(&cpg, function.id, &sites, &uses)?;
        after += refined.violations().len();
        set_aside += refined.refuted_by_disjoint_fields().len()
            + refined.refuted_by_borrowed_receivers().len();
    }
    println!(
        "ownership findings: {before} from syntax, {after} after the facts \
         ({set_aside} set aside with a stated reason, the rest by copy facts)"
    );

    // 6. What does each call reach?
    let resolutions = join_call_resolutions(&cpg, &facts)?;
    let (mut one, mut elsewhere, mut open, mut unknown) = (0, 0, 0, 0);
    for node in cpg.nodes() {
        if !matches!(node.kind, CpgNodeKind::Call { .. }) {
            continue;
        }
        match resolutions.targets_at(node.id, &facts) {
            Some(CallTargets::One(_)) => one += 1,
            Some(CallTargets::Elsewhere) => elsewhere += 1,
            Some(CallTargets::OneOf { .. }) => open += 1,
            Some(CallTargets::Unknown) | None => unknown += 1,
        }
    }
    println!(
        "calls: {one} reach one definition in this file, {elsewhere} one outside it, \
         {open} one of several, {unknown} not resolved"
    );
    Ok(())
}
