//! Differential controls: what the compiler facts say, written down as
//! tables that an independent tool is asked to confirm.
//!
//! Each table under `tests/fixtures/rust-facts/controls/` has a libcpg
//! side and a tool side. The tests here derive the libcpg side from the
//! committed fact files and require it to equal the table. The script
//! `scripts/rust_facts_controls.py` derives the tool side (rustc's own
//! borrow checker, CodeQL, Prusti) and requires the same of it. The
//! runtime control needs no table: it runs the fixture and compares what
//! was dropped with what the facts said would be.
//!
//! `LIBCPG_BLESS_CONTROLS=1` rewrites the libcpg columns instead of
//! checking them. See `docs/components/rust-facts/controls.md`.

#[cfg(feature = "lang-rust")]
#[allow(dead_code)]
#[path = "../../tests/fixtures/rust-facts/cancellation_runtime.rs"]
mod runtime_fixture;

#[cfg(feature = "lang-rust")]
mod with_parser {
    use super::super::authz_tests::with_parser as authz;
    use super::super::join_tests::with_parser::graph;
    use super::super::resolution_tests::with_parser as resolution;
    use super::super::tests::fixture_policy;
    use super::super::uses_tests::with_parser as uses;
    use super::super::*;
    use super::runtime_fixture;
    use std::collections::BTreeMap;
    use std::fmt::Write as _;
    use std::future::Future;
    use std::path::PathBuf;
    use std::pin::pin;
    use std::sync::atomic::Ordering;
    use std::task::{Context, Poll, Waker};

    fn controls_directory() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rust-facts/controls")
    }

    /// The 1-based line and column (in bytes) of `offset` in `source`.
    fn position(source: &str, offset: usize) -> (usize, usize) {
        let before = &source[..offset];
        let line = before.matches('\n').count() + 1;
        let column = offset - before.rfind('\n').map_or(0, |found| found + 1) + 1;
        (line, column)
    }

    /// Requires the first `libcpg_columns` tab-separated columns of each
    /// row of the committed table `name` to equal `rows`, or rewrites
    /// them, keeping the tool's columns, when blessing.
    fn check_table(name: &str, header: &str, libcpg_columns: usize, rows: &[String]) {
        let path = controls_directory().join(name);
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        let committed_rows: Vec<&str> = committed
            .lines()
            .filter(|line| !line.starts_with('#') && !line.is_empty())
            .collect();
        if std::env::var_os("LIBCPG_BLESS_CONTROLS").is_some() {
            let mut text = format!("# {header}\n");
            for (index, row) in rows.iter().enumerate() {
                let tool: Vec<&str> = committed_rows
                    .get(index)
                    .map(|line| line.split('\t').skip(libcpg_columns).collect())
                    .unwrap_or_default();
                text.push_str(row);
                for column in tool {
                    text.push('\t');
                    text.push_str(column);
                }
                text.push('\n');
            }
            std::fs::write(&path, text).expect("the controls directory is writable");
            return;
        }
        let libcpg_side: Vec<String> = committed_rows
            .iter()
            .map(|line| {
                line.split('\t')
                    .take(libcpg_columns)
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect();
        assert_eq!(libcpg_side, rows, "{name}: the facts and the table differ");
    }

    /// T9a. The manifest names every control, its fixture, its fact file
    /// and its tool, and counts the classes of its table. No row of any
    /// table may be a disagreement.
    #[test]
    fn the_manifest_lists_every_control_and_counts_its_table() {
        let directory = controls_directory();
        let manifest = std::fs::read_to_string(directory.join("manifest.tsv"))
            .expect("the manifest is committed");
        let mut listed_tables = Vec::new();
        let mut tasks = Vec::new();
        for line in manifest.lines().filter(|line| !line.starts_with('#')) {
            let cells: Vec<&str> = line.split('\t').collect();
            let [control, task, fixture, facts, tool, version, table, agreement, explained, unsupported] =
                cells[..]
            else {
                panic!("{line}: ten columns are required");
            };
            assert!(!control.is_empty() && !tool.is_empty() && !version.is_empty());
            tasks.push(task);
            let fixtures = directory.parent().expect("the fixture directory");
            assert!(fixtures.join(fixture).is_file(), "{fixture} is missing");
            assert!(fixtures.join(facts).is_file(), "{facts} is missing");
            if table == "-" {
                continue;
            }
            listed_tables.push(table.to_owned());
            let text = std::fs::read_to_string(directory.join(table)).expect("the table exists");
            let mut classes: BTreeMap<&str, usize> = BTreeMap::new();
            for row in text.lines().filter(|row| !row.starts_with('#')) {
                let class = row.rsplit('\t').next().expect("a last column");
                let class = class.split(':').next().expect("a class name");
                *classes.entry(class).or_default() += 1;
            }
            let count = |class: &str| classes.get(class).copied().unwrap_or(0).to_string();
            assert_eq!(
                [count("agreement"), count("explained"), count("unsupported")],
                [agreement, explained, unsupported],
                "{table}: the manifest's counts are stale"
            );
            assert_eq!(
                classes
                    .keys()
                    .copied()
                    .filter(|class| {
                        !matches!(*class, "agreement" | "explained" | "unsupported")
                    })
                    .collect::<Vec<_>>(),
                Vec::<&str>::new(),
                "{table}: a row is a disagreement or has no class"
            );
        }
        assert_eq!(tasks, ["T9b", "T9c", "T9d", "T9e"]);
        let mut tables: Vec<String> = std::fs::read_dir(&directory)
            .expect("the controls directory exists")
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| name.ends_with(".tsv") && name != "manifest.tsv")
            .collect();
        tables.sort();
        listed_tables.sort();
        assert_eq!(tables, listed_tables, "a table is not in the manifest");
    }

    /// T9b. Every place the compiler facts say is copied or moved, for
    /// rustc's borrow checker to confirm: reusing a moved place must be
    /// error E0382, and reusing a copied one must compile.
    #[test]
    fn the_transfer_table_is_what_the_place_use_facts_say() {
        let facts = uses::facts();
        let source = uses::SOURCE;
        let mut rows: Vec<(usize, usize, String)> = facts
            .uses()
            .iter()
            .filter_map(|fact| {
                let access = match fact.access {
                    PlaceAccess::Copy => "copy",
                    PlaceAccess::Move => "move",
                    _ => return None,
                };
                // Only a place written in the source can be reused in a
                // probe: a variable, a field, an element. The compiler
                // also moves temporaries such as `a + b`.
                let expression = &source[fact.start_byte..fact.end_byte];
                if !expression.chars().all(|character| {
                    character.is_alphanumeric() || matches!(character, '_' | '.' | '[' | ']')
                }) {
                    return None;
                }
                let (line, column) = position(source, fact.start_byte);
                Some((
                    fact.start_byte,
                    fact.end_byte,
                    format!(
                        "{}\t{}\t{line}\t{column}\t{}\t{access}",
                        fact.start_byte,
                        fact.end_byte,
                        &source[fact.start_byte..fact.end_byte]
                    ),
                ))
            })
            .collect();
        rows.sort();
        rows.dedup();
        let rows: Vec<String> = rows.into_iter().map(|(_, _, row)| row).collect();
        assert!(rows.iter().any(|row| row.ends_with("\tmove")));
        assert!(rows.iter().any(|row| row.ends_with("\tcopy")));
        check_table(
            "rustc-transfers.tsv",
            "start_byte\tend_byte\tline\tcolumn\texpression\tfacts\trustc\tclass",
            6,
            &rows,
        );
    }

    /// T9c. Every call the compiler facts resolve, with the name of the
    /// one definition reached when it is written in the file, for
    /// CodeQL's static call targets to be compared with.
    #[test]
    fn the_call_target_table_is_what_the_resolution_facts_say() {
        let facts = resolution::facts();
        let source = resolution::SOURCE;
        let mut rows: Vec<(usize, usize, String)> = facts
            .calls()
            .iter()
            .map(|call| {
                let (line, column) = position(source, call.call_start);
                let (end_line, end_column) = position(source, call.call_end);
                let target = match (call.kind.is_exact(), call.target) {
                    (true, Some((start, end)))
                        if source[start..end]
                            .chars()
                            .all(|character| character.is_alphanumeric() || character == '_') =>
                    {
                        &source[start..end]
                    }
                    (true, Some(_)) => "<closure>",
                    (true, None) => "<elsewhere>",
                    (false, _) => "<not-exact>",
                };
                (
                    call.call_start,
                    call.call_end,
                    format!(
                        "{line}\t{column}\t{end_line}\t{end_column}\t{:?}\t{target}",
                        call.kind
                    ),
                )
            })
            .collect();
        rows.sort();
        let rows: Vec<String> = rows.into_iter().map(|(_, _, row)| row).collect();
        check_table(
            "codeql-call-targets.tsv",
            "line\tcolumn\tend_line\tend_column\tkind\tfacts_target\tcodeql_target\tclass",
            6,
            &rows,
        );
    }

    /// T9d. What libcpg does with each deleting function of the
    /// authorization fixture, for Prusti to prove or refute that the
    /// peers' check holds where the deletion runs.
    #[test]
    fn the_authorization_table_is_what_the_refinement_does() {
        let facts = authz::facts();
        let cpg = authz::analysed_graph();
        let before = authz::analysis(&cpg);
        let resolutions =
            join_call_resolutions(&cpg, &facts).expect("the facts describe this source");
        let refined = refine_authz_with_resolutions(&cpg, before, &resolutions, &facts)
            .expect("the join is of this compilation");
        let mut verdict: BTreeMap<&str, &str> = BTreeMap::new();
        for found in &refined.analysis().findings {
            verdict.insert(authz::function_of(&cpg, found), "kept");
        }
        for found in refined.refuted_by_resolved_guards() {
            verdict.insert(authz::function_of(&cpg, found), "set_aside");
        }
        // Every function that deletes, in source order.
        let mut rows = Vec::new();
        let mut rest = authz::SOURCE;
        while let Some(found) = rest.find("fn ") {
            rest = &rest[found + 3..];
            let name = &rest[..rest.find(['(', '<']).expect("a parameter list")];
            let body_end = rest.find("\n    }\n").or_else(|| rest.find("\n}\n"));
            let body = &rest[..body_end.unwrap_or(rest.len())];
            let next_function = body.find("fn ").unwrap_or(body.len());
            if body[..next_function].contains(".delete(") {
                rows.push(format!(
                    "{name}\t{}",
                    verdict.get(name).copied().unwrap_or("not_reported")
                ));
            }
        }
        assert_eq!(rows.len(), 26);
        // The soundness direction of the control: whatever libcpg sets
        // aside, the table's Prusti column must say is proved.
        let committed = std::fs::read_to_string(controls_directory().join("prusti-authz.tsv"))
            .unwrap_or_default();
        for line in committed
            .lines()
            .filter(|line| line.contains("\tset_aside"))
        {
            assert!(line.contains("\tset_aside\tproved\t"), "{line}");
        }
        check_table(
            "prusti-authz.tsv",
            "function\tlibcpg\tprusti\tclass",
            2,
            &rows,
        );
    }

    const RUNTIME_LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/cancellation_runtime.rs";
    const RUNTIME_SOURCE: &str =
        include_str!("../../tests/fixtures/rust-facts/cancellation_runtime.rs");
    const RUNTIME_FILE: &[u8] =
        include_bytes!("../../tests/fixtures/rust-facts/cancellation_runtime.use.complete");

    /// Polls `future` `polls` times, each of which must suspend, then
    /// drops it, and returns the guards dropped by that cancellation as
    /// a bit mask.
    fn dropped_by_cancelling<F: Future>(future: F, polls: usize) -> u32 {
        runtime_fixture::DROPPED.store(0, Ordering::SeqCst);
        let before;
        {
            let mut future = pin!(future);
            let mut context = Context::from_waker(Waker::noop());
            for _ in 0..polls {
                assert!(matches!(future.as_mut().poll(&mut context), Poll::Pending));
            }
            before = runtime_fixture::DROPPED.load(Ordering::SeqCst);
            // Leaving the block drops the suspended future.
        }
        runtime_fixture::DROPPED.load(Ordering::SeqCst) & !before
    }

    /// T9e. The fixture is compiled into this test and really cancelled
    /// at each await. The guards whose destructors then run must be the
    /// variables the facts say a cancellation there drops.
    #[test]
    fn a_real_cancellation_drops_exactly_what_the_facts_say() {
        let policy = UseIngestPolicy {
            expected_worker_sha256: fixture_policy().expected_worker_sha256,
            limits: UseWireLimits::local_test(),
        };
        let facts = ingest_published_uses(
            RUNTIME_FILE,
            RUNTIME_SOURCE.as_bytes(),
            RUNTIME_LABEL,
            &policy,
        )
        .expect("the committed runtime fixture is a valid published file");
        let cpg = graph(RUNTIME_SOURCE);
        let suspensions = join_suspensions(&cpg, &facts).expect("the facts describe this source");
        let stored = join_stored_variables(&cpg, &facts).expect("the facts describe this source");
        let types = join_local_types(&cpg, &facts).expect("the facts describe this source");
        let rows = cancellation_drops(&suspensions, &stored, &types, &facts)
            .expect("the joins are of one compilation");
        // The guard number each variable of `checkpoint` holds.
        let guard_bit = |name: &str| match name {
            "text" => 1_u32 << 0,
            "guard" => 1 << 1,
            "scratch" => 1 << 2,
            other => panic!("{other} holds no guard"),
        };
        let predicted = |await_text: &str| -> u32 {
            let start = RUNTIME_SOURCE
                .find(await_text)
                .expect("the await is in the fixture");
            let end = start + await_text.len();
            let suspension = facts
                .suspensions()
                .iter()
                .position(|point| point.end_byte == end)
                .expect("the await has a suspension fact");
            rows.iter()
                .filter(|row| row.suspension == suspension)
                .map(|row| {
                    assert_eq!(row.drop, DropAtCancellation::Needed);
                    let range = cpg.node(row.declaration).expect("node exists").range;
                    guard_bit(&RUNTIME_SOURCE[range.start as usize..range.end as usize])
                })
                .fold(0, |mask, bit| mask | bit)
        };
        let checkpoint = || runtime_fixture::checkpoint(runtime_fixture::Guard(0), 7);
        // Cancelled at the first await: `scratch` was dropped before it.
        let first = predicted("let first = Pause::new().await");
        assert_eq!(first, 0b011);
        assert_eq!(dropped_by_cancelling(checkpoint(), 1), first);
        // Cancelled at the second await: `guard` was dropped before it.
        let second = predicted("let second = Pause::new().await");
        assert_eq!(second, 0b001);
        assert_eq!(dropped_by_cancelling(checkpoint(), 2), second);
        // A future that keeps only integers drops no guard.
        assert_eq!(dropped_by_cancelling(runtime_fixture::plain(3), 1), 0);

        // The same predictions, for Miri to confirm on a standalone
        // build of the fixture.
        let mut table_rows = Vec::new();
        for (cancelled_at, mask) in [("first_await", first), ("second_await", second)] {
            let mut row = String::new();
            write!(row, "{cancelled_at}\t{mask:03b}").expect("writing to a string");
            table_rows.push(row);
        }
        // `plain` keeps no variable that needs drop: the facts list none
        // at its await.
        let plain_suspension = facts
            .suspensions()
            .iter()
            .position(|point| RUNTIME_SOURCE[point.end_byte..].starts_with(" + doubled"))
            .expect("the await of `plain` has a suspension fact");
        assert!(rows.iter().all(|row| row.suspension != plain_suspension));
        table_rows.push("plain_await\t000".to_owned());
        check_table(
            "miri-cancellation.tsv",
            "cancelled_at\tfacts_dropped\tmiri_dropped\tclass",
            2,
            &table_rows,
        );
    }
}
