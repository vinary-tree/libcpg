//! An index from source text to the compiler facts published for it.
//!
//! A caller that analyses many files holds one [`FactStore`] and asks it,
//! for each file, "which compilations described exactly this text?". The
//! same text can have several compilations (different compiler arguments or
//! target), so a lookup returns every one, in a fixed order.
//!
//! The store only holds values that ingestion accepted
//! ([`RustFacts`], [`RustControlFacts`]); it performs no I/O and never
//! weakens their identity gate: a lookup hashes the queried text and returns
//! a unit only when that unit describes the text exactly.
//!
//! Modelled in `formal/rocq/RustFactsStore.v` (invariants S0 to S5).

use std::collections::BTreeMap;
use std::sync::Arc;

use libcpg_rust_fact_wire::receipt;

use super::{FactUnit, RustControlFacts, RustFacts};

/// Key of one stored compilation: the compiled text, then the fact bytes.
type UnitKey = ([u8; 32], [u8; 32]);

/// Facts that carry the identity of the compilation they describe.
pub trait UnitTagged {
    /// Identity of the compilation.
    fn fact_unit(&self) -> &FactUnit;
}

impl UnitTagged for RustFacts {
    fn fact_unit(&self) -> &FactUnit {
        self.unit()
    }
}

impl UnitTagged for RustControlFacts {
    fn fact_unit(&self) -> &FactUnit {
        self.unit()
    }
}

/// An index of one kind of fact, keyed by compiled text and fact bytes.
#[derive(Debug, Clone)]
pub struct UnitIndex<T> {
    entries: BTreeMap<UnitKey, Arc<T>>,
}

impl<T> Default for UnitIndex<T> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }
}

impl<T: UnitTagged> UnitIndex<T> {
    /// Adds `facts`. Returns `false`, changing nothing, when facts with the
    /// same compiled text and the same fact bytes are already present.
    pub fn insert(&mut self, facts: T) -> bool {
        let unit = facts.fact_unit();
        let key = (unit.source_sha256, unit.wire_sha256);
        match self.entries.entry(key) {
            std::collections::btree_map::Entry::Occupied(_) => false,
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(Arc::new(facts));
                true
            }
        }
    }

    /// Every stored compilation that compiled exactly `source`, ordered by
    /// the SHA-256 of its fact bytes.
    #[must_use]
    pub fn lookup(&self, source: &[u8]) -> Vec<Arc<T>> {
        let digest = receipt::sha256(source);
        self.entries
            .range((digest, [0; 32])..=(digest, [u8::MAX; 32]))
            .filter(|(_, facts)| facts.fact_unit().describes_source(source))
            .map(|(_, facts)| Arc::clone(facts))
            .collect()
    }

    /// Number of stored compilations.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing is stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Site and control facts for many source files.
#[derive(Debug, Clone, Default)]
pub struct FactStore {
    /// Copy and Move site facts.
    pub sites: UnitIndex<RustFacts>,
    /// Control-flow facts.
    pub control: UnitIndex<RustControlFacts>,
}
