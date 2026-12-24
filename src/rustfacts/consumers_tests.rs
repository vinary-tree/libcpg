//! Negative controls for the consumer map
//! (`docs/components/rust-facts/consumer-map.md`): the syntactic
//! concurrency analyses find nothing on a Rust graph. Lock order is
//! found from compiler facts instead (`locks.rs`), without changing
//! what these analyses return.

#[cfg(feature = "lang-rust")]
mod with_parser {
    use super::super::join_tests::with_parser::graph;
    use crate::analysis::concurrency::{
        atomicity_candidates, communication_deadlocks, may_happen_in_parallel,
    };

    /// Two functions take two locks in opposite orders, a thread is
    /// spawned, and a user type has a method that is merely named `lock`.
    const SOURCE: &str = r#"
use std::sync::Mutex;

pub struct Ledger {
    total: u32,
}

impl Ledger {
    pub fn lock(&self) -> u32 {
        self.total
    }
}

static LEFT: Mutex<u32> = Mutex::new(1);
static RIGHT: Mutex<u32> = Mutex::new(2);

pub fn forward() -> u32 {
    let left = LEFT.lock().expect("not poisoned");
    let right = RIGHT.lock().expect("not poisoned");
    *left + *right
}

pub fn backward() -> u32 {
    let right = RIGHT.lock().expect("not poisoned");
    let left = LEFT.lock().expect("not poisoned");
    *left + *right
}

pub fn spawned(ledger: Ledger) -> u32 {
    let worker = std::thread::spawn(forward);
    let own = ledger.lock() + backward();
    own + worker.join().expect("the worker returns")
}

pub async fn suspended() -> u32 {
    let left = *LEFT.lock().expect("not poisoned");
    std::future::ready(left).await
}
"#;

    #[test]
    fn the_rust_frontend_labels_no_lock_and_no_spawn() {
        let cpg = graph(SOURCE);
        assert!(cpg.nodes().count() > 50);
        assert!(cpg.nodes().all(|node| node.lock_kind.is_none()));
        assert!(cpg.nodes().all(|node| node.message_kind.is_none()));
    }

    #[test]
    fn the_concurrency_analyses_report_nothing_on_rust() {
        // The source has a real lock-order inversion, a spawned thread and
        // a lock taken in an async body. The analyses read lock and spawn
        // labels that no Rust frontend sets, so they see none of it, and
        // there is no finding for a compiler fact to refute.
        let cpg = graph(SOURCE);
        assert!(communication_deadlocks(&cpg).is_empty());
        let parallel = may_happen_in_parallel(&cpg);
        assert!(parallel.is_empty());
        assert!(atomicity_candidates(&cpg, &parallel).is_empty());
    }
}
