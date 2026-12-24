//! The fact pipeline at a size and depth the other fixtures do not reach.
//!
//! `tests/fixtures/rust-facts/scale.rs` is generated: a field read through
//! 32 nested structs, 32 nested `if`s, and 120 functions that each copy
//! one field of a value and move another. Its fact file was published by
//! the same driver as the other fixtures. See
//! `docs/components/rust-facts/performance.md`.

#[cfg(feature = "lang-rust")]
mod with_parser {
    use super::super::join_tests::with_parser::graph;
    use super::super::tests::fixture_policy;
    use super::super::*;
    use crate::{borrow_check, BorrowViolationKind, CodePropertyGraph, CpgNodeKind, NodeId};

    const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/scale.rs";
    const SOURCE: &str = include_str!("../../tests/fixtures/rust-facts/scale.rs");
    const FILE: &[u8] = include_bytes!("../../tests/fixtures/rust-facts/scale.use.complete");
    /// The functions `wide_0` to `wide_119`.
    const WIDE: usize = 120;
    /// The stack every step below is given.
    const SMALL_STACK: usize = 64 * 1024;

    fn policy(limits: UseWireLimits) -> UseIngestPolicy {
        UseIngestPolicy {
            expected_worker_sha256: fixture_policy().expected_worker_sha256,
            limits,
        }
    }

    fn facts() -> RustUseFacts {
        ingest_published_uses(
            FILE,
            SOURCE.as_bytes(),
            LABEL,
            &policy(UseWireLimits::local_test()),
        )
        .expect("the committed scale fixture is a valid published file")
    }

    fn sites(cpg: &CodePropertyGraph) -> SiteJoin {
        let site_policy = IngestPolicy {
            expected_worker_sha256: fixture_policy().expected_worker_sha256,
            limits: UseWireLimits::local_test().uses.base,
        };
        let sites = ingest_published(FILE, SOURCE.as_bytes(), LABEL, &site_policy)
            .expect("a place-use file is also a valid site file");
        join_sites(cpg, &sites).expect("site facts describe the graph's source")
    }

    /// Runs `work` on a thread with a 64 KiB stack.
    fn on_a_small_stack<T: Send>(work: impl FnOnce() -> T + Send) -> T {
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .stack_size(SMALL_STACK)
                .spawn_scoped(scope, work)
                .expect("the thread starts")
                .join()
                .expect("the work does not overflow its stack or panic")
        })
    }

    fn wide_functions(cpg: &CodePropertyGraph) -> Vec<NodeId> {
        cpg.nodes()
            .filter(|node| {
                matches!(&node.kind, CpgNodeKind::Function { signature }
                    if signature.name.starts_with("wide_"))
            })
            .map(|node| node.id)
            .collect()
    }

    #[test]
    fn every_step_fits_a_64_kib_stack_and_finds_what_the_fixture_holds() {
        // Parsing is tree-sitter's and the graph builder's work, not this
        // module's; it is given the test thread's own stack.
        let cpg = graph(SOURCE);
        let wide = wide_functions(&cpg);
        assert_eq!(wide.len(), WIDE);

        let facts = on_a_small_stack(facts);
        assert_eq!(facts.body_definitions().len(), WIDE + 3);
        assert_eq!(facts.resolution_excluded(), 0);

        let (uses, sites, resolutions, types, lifetimes) = on_a_small_stack(|| {
            (
                join_place_uses(&cpg, &facts).expect("the facts describe this source"),
                sites(&cpg),
                join_call_resolutions(&cpg, &facts).expect("the facts describe this source"),
                join_local_types(&cpg, &facts).expect("the facts describe this source"),
                join_variable_lifetimes(&cpg, &facts).expect("the facts describe this source"),
            )
        });
        // One copied and one moved field in each wide function.
        let transfers = |access: PlaceAccess| {
            uses.matched()
                .iter()
                .filter(|matched| facts.uses()[matched.fact].access == access)
                .count()
        };
        assert_eq!(transfers(PlaceAccess::Copy), WIDE);
        assert_eq!(transfers(PlaceAccess::Move), WIDE);
        // Each wide function calls `measure`, defined in the file.
        let to_measure = resolutions
            .matched()
            .iter()
            .filter(|found| found.target.is_some())
            .count();
        assert!(to_measure >= WIDE, "{to_measure}");
        assert!(types.matched().len() >= 2 * WIDE);
        assert!(lifetimes.lifetimes().len() >= 2 * WIDE);

        // The refinement: without facts each wide function is reported
        // for using `pair` after `pair.left` was taken; with them none is.
        let (before, after) = on_a_small_stack(|| {
            let mut before = 0_usize;
            let mut after = 0_usize;
            for &function in &wide {
                before += borrow_check(&cpg, function)
                    .expect("the function is in the graph")
                    .iter()
                    .filter(|found| found.kind == BorrowViolationKind::UseAfterMove)
                    .count();
                let refined = borrow_check_with_all_facts(&cpg, function, &sites, &uses)
                    .expect("the joins describe this source");
                assert_eq!(refined.applied().len(), 1);
                after += refined.violations().len();
            }
            (before, after)
        });
        assert_eq!(before, WIDE);
        assert_eq!(after, 0);
    }

    #[test]
    fn a_path_deeper_than_the_wire_carries_has_no_fact_and_changes_nothing() {
        let facts = facts();
        // `value.inner. ... .count` is 33 steps from its local. The wire
        // format carries at most eight; the driver leaves the row out.
        let deepest = facts.uses().iter().map(|fact| fact.path.len()).max();
        assert_eq!(deepest, Some(1));
        let cpg = graph(SOURCE);
        let uses = join_place_uses(&cpg, &facts).expect("the facts describe this source");
        let deep = cpg
            .nodes()
            .find(|node| {
                matches!(&node.kind, CpgNodeKind::Function { signature }
                    if &*signature.name == "deep_field_copy_then_move")
            })
            .expect("the deep function is in the graph")
            .id;
        // No fact, so no refinement: the syntactic finding stays.
        let plain = borrow_check(&cpg, deep).expect("the function is in the graph");
        let refined = borrow_check_with_all_facts(&cpg, deep, &sites(&cpg), &uses)
            .expect("the joins describe this source");
        assert!(refined.applied().is_empty());
        assert_eq!(refined.violations(), plain.as_slice());
    }

    #[test]
    fn a_budget_one_row_too_small_refuses_the_file() {
        let facts = facts();
        let roomy = UseWireLimits::local_test();
        let refused = |limits: UseWireLimits| {
            ingest_published_uses(FILE, SOURCE.as_bytes(), LABEL, &policy(limits)).is_err()
        };
        let mut tight = roomy;
        tight.uses.uses = facts.uses().len() - 1;
        assert!(refused(tight), "place-use rows");
        let mut tight = roomy;
        tight.events = facts.events().len() - 1;
        assert!(refused(tight), "event rows");
        let mut tight = roomy;
        tight.resolutions = facts.local_types().len() - 1;
        assert!(refused(tight), "resolution rows");
        let mut tight = roomy;
        tight.loans = facts.loans().len() - 1;
        assert!(refused(tight), "loan rows");
        let mut tight = roomy;
        tight.uses.base.bodies = facts.body_definitions().len() - 1;
        assert!(refused(tight), "bodies");
        let mut tight = roomy;
        // This bound is on the payload inside the file, which is the
        // file less its receipt; half the file is below it.
        tight.uses.base.artifact_bytes = FILE.len() / 2;
        assert!(refused(tight), "payload bytes");
        let mut tight = roomy;
        tight.uses.base.total_source_bytes = SOURCE.len() - 1;
        assert!(refused(tight), "source bytes");
        // The exact sizes are accepted.
        let mut exact = roomy;
        exact.uses.uses = facts.uses().len();
        exact.events = facts.events().len();
        assert!(!refused(exact));
    }

    #[test]
    fn two_runs_give_equal_results() {
        let cpg = graph(SOURCE);
        let (first, second) = (facts(), facts());
        assert_eq!(first, second);
        let joined = |facts: &RustUseFacts| {
            join_place_uses(&cpg, facts).expect("the facts describe this source")
        };
        assert_eq!(joined(&first), joined(&second));
    }
}
