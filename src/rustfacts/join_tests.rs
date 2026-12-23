//! Property tests extracted from `formal/rocq/RustFactsSiteJoin.v` (J0 to J5).

use super::*;
use proptest::prelude::*;

type Key = u8;

fn keys() -> impl Strategy<Value = Vec<Key>> {
    // A small key space makes repeated keys on either side common.
    prop::collection::vec(0_u8..6, 0..9)
}

fn occurrences(keys: &[Key], key: Key) -> usize {
    keys.iter().filter(|&&other| other == key).count()
}

/// Independent statement of the model's `Matched`, by brute force.
fn independently_matched(sites: &[Key], nodes: &[Key]) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    for (site, &site_key) in sites.iter().enumerate() {
        for (node, &node_key) in nodes.iter().enumerate() {
            if site_key == node_key
                && occurrences(sites, site_key) == 1
                && occurrences(nodes, site_key) == 1
            {
                pairs.push((site, node));
            }
        }
    }
    pairs
}

fn matched_keys(sites: &[Key], nodes: &[Key]) -> Vec<Key> {
    let mut keys: Vec<_> = match_by_unique_key(sites, nodes)
        .into_iter()
        .map(|(site, _)| sites[site])
        .collect();
    keys.sort_unstable();
    keys
}

proptest! {
    #[test]
    fn prop_j0_join_equals_the_unique_key_rule(sites in keys(), nodes in keys()) {
        let pairs = match_by_unique_key(&sites, &nodes);
        prop_assert_eq!(&pairs, &independently_matched(&sites, &nodes));
        for (site, node) in pairs {
            prop_assert_eq!(sites[site], nodes[node]);
        }
    }

    #[test]
    fn prop_j1_each_site_matches_at_most_one_node(sites in keys(), nodes in keys()) {
        let pairs = match_by_unique_key(&sites, &nodes);
        let mut seen: Vec<_> = pairs.iter().map(|&(site, _)| site).collect();
        seen.dedup();
        prop_assert_eq!(seen.len(), pairs.len());
    }

    #[test]
    fn prop_j2_each_node_matches_at_most_one_site(sites in keys(), nodes in keys()) {
        let pairs = match_by_unique_key(&sites, &nodes);
        let mut seen: Vec<_> = pairs.iter().map(|&(_, node)| node).collect();
        seen.sort_unstable();
        seen.dedup();
        prop_assert_eq!(seen.len(), pairs.len());
    }

    #[test]
    fn prop_j3_join_ignores_row_and_node_order(
        (sites, sites_reordered) in keys().prop_flat_map(|keys| (Just(keys.clone()), Just(keys).prop_shuffle())),
        (nodes, nodes_reordered) in keys().prop_flat_map(|keys| (Just(keys.clone()), Just(keys).prop_shuffle())),
    ) {
        prop_assert_eq!(
            matched_keys(&sites, &nodes),
            matched_keys(&sites_reordered, &nodes_reordered)
        );
    }

    #[test]
    fn prop_j4_a_colliding_row_or_node_only_removes_matches(
        sites in keys(),
        nodes in keys(),
        added in 0_u8..6,
    ) {
        let before = match_by_unique_key(&sites, &nodes);
        let mut more_sites = sites.clone();
        more_sites.push(added);
        for pair in match_by_unique_key(&more_sites, &nodes) {
            // A pair between an existing row and a node existed before.
            prop_assert!(pair.0 == sites.len() || before.contains(&pair));
        }
        let mut more_nodes = nodes.clone();
        more_nodes.push(added);
        for pair in match_by_unique_key(&sites, &more_nodes) {
            prop_assert!(pair.1 == nodes.len() || before.contains(&pair));
        }
    }
}

#[cfg(feature = "lang-rust")]
pub(crate) mod with_parser {
    use super::super::tests::{fixture_policy, FIXTURE_FILE, FIXTURE_LABEL, FIXTURE_SOURCE};
    use super::*;
    use crate::{CodePropertyGraph, CpgBuilder, Language, TreeSitterCpgBuilder};

    pub(crate) fn graph(source: &str) -> CodePropertyGraph {
        TreeSitterCpgBuilder::new()
            .build(source, Language::Rust)
            .expect("the fixture parses")
            .with_source_code(source)
    }

    pub(crate) fn fixture_facts() -> RustFacts {
        ingest_published(
            FIXTURE_FILE,
            FIXTURE_SOURCE.as_bytes(),
            FIXTURE_LABEL,
            &fixture_policy(),
        )
        .expect("the committed fixture is a valid published file")
    }

    #[test]
    fn real_compiler_facts_pair_with_the_graph_operands() {
        let cpg = graph(FIXTURE_SOURCE);
        let facts = fixture_facts();
        let join = join_sites(&cpg, &facts).expect("facts describe the graph's source");
        let relations: Vec<_> = join.matched().iter().map(|pair| pair.relation).collect();
        assert_eq!(
            relations,
            [SiteRelation::Copy, SiteRelation::Copy, SiteRelation::Move]
        );
        assert!(join.compiler_only().is_empty());
        assert!(join.source_only().is_empty());
        for pair in join.matched() {
            let node = cpg.node(pair.operand).expect("matched operand exists");
            let fact = &facts.sites()[pair.site];
            assert_eq!(
                (node.range.start as usize, node.range.end as usize),
                (fact.start_byte, fact.end_byte)
            );
            assert_eq!(join.relation_at(pair.operand), Some(pair.relation));
        }
        assert_eq!(join.unit(), facts.unit());
    }

    #[test]
    fn a_graph_without_source_text_is_refused() {
        let cpg = TreeSitterCpgBuilder::new()
            .build(FIXTURE_SOURCE, Language::Rust)
            .expect("the fixture parses");
        // Only meaningful while the builder leaves the source text unattached.
        if cpg.source_code().is_none() {
            assert_eq!(
                join_sites(&cpg, &fixture_facts()),
                Err(JoinRefusal::SourceUnavailable)
            );
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn prop_j5_facts_for_other_source_match_nothing(
            position in any::<prop::sample::Index>(),
            inserted in prop::sample::select(vec![' ', '\n']),
        ) {
            // Inserting white space at a character boundary keeps the program
            // valid but changes its bytes, so the facts no longer describe it.
            let at = position.index(FIXTURE_SOURCE.len() + 1);
            let mut edited = FIXTURE_SOURCE.to_owned();
            edited.insert(at, inserted);
            let cpg = graph(&edited);
            prop_assert_eq!(join_sites(&cpg, &fixture_facts()), Err(JoinRefusal::SourceMismatch));
        }
    }
}
