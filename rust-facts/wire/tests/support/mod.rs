//! Builders shared by the integration tests of the place-use file family.
#![allow(dead_code)]

use libcpg_rust_fact_wire::loans::LoanRows;
use libcpg_rust_fact_wire::resolution::ResolutionRows;
use libcpg_rust_fact_wire::uses::UseLedger;
use libcpg_rust_fact_wire::{
    Artifact, Body, Input, Ledger, Limits, Source, TrustedSource, receipt, source_manifest_for_one,
};

pub const LABEL: &str = "unit.rs";
pub const SOURCE_BYTES: u64 = 64;

pub fn trusted() -> TrustedSource {
    TrustedSource {
        path_label: LABEL.to_owned(),
        bytes: vec![b'a'; SOURCE_BYTES as usize],
    }
}

fn input(kind: u16, value: impl Into<Vec<u8>>) -> Input {
    Input {
        kind,
        ordinal: 0,
        value: value.into(),
    }
}

/// A valid site artifact with two bodies and no sites. `first` and `second`
/// are the caller's body IDs; canonically the first body is 0.
pub fn base(first: u32, second: u32) -> Artifact {
    let trusted = trusted();
    let row = Source {
        id: 0,
        sha256: receipt::sha256(&trusted.bytes),
        byte_length: SOURCE_BYTES,
        path_label: LABEL.to_owned(),
    };
    let manifest =
        source_manifest_for_one(&row, &trusted, &Limits::local_test()).expect("source manifest");
    let mut environment = Vec::new();
    environment.extend_from_slice(&6_u16.to_le_bytes());
    environment.extend_from_slice(b"LC_ALL");
    environment.extend_from_slice(&1_u32.to_le_bytes());
    environment.extend_from_slice(b"C");
    let ledger = |body_id| Ledger {
        body_id,
        visited_eligible: 0,
        emitted_rows: 0,
        excluded_scanned_use_sites: 0,
    };
    Artifact {
        minor: 0,
        inputs: vec![
            input(1, [1]),
            input(2, [0x22; 20]),
            input(3, *b"rustc 1.100.0-nightly"),
            input(4, [0x44; 32]),
            input(5, [0x55; 32]),
            input(6, *b"x86_64-unknown-linux-gnu"),
            input(7, 2024_u16.to_le_bytes()),
            input(8, *b"unit"),
            input(9, [1]),
            input(10, *b"rustc"),
            input(11, environment),
            input(12, manifest),
            input(13, *b"LLVM 21"),
            input(14, [0xee; 32]),
        ],
        sources: vec![row],
        bodies: vec![
            Body {
                id: first,
                opaque_def_path_hash: [0xaa; 16],
                diagnostic_name: "f".to_owned(),
            },
            Body {
                id: second,
                opaque_def_path_hash: [0xbb; 16],
                diagnostic_name: "g".to_owned(),
            },
        ],
        sites: vec![],
        ledgers: vec![ledger(first), ledger(second)],
        extensions: vec![],
    }
}

/// Ledgers that close for rows with the given bodies, with `excluded`
/// extra visits per body.
pub fn closing(bodies: impl Iterator<Item = u32> + Clone, excluded: u64) -> Vec<UseLedger> {
    (0..2)
        .map(|body| {
            let emitted = bodies.clone().filter(|&row| row == body).count() as u64;
            UseLedger {
                body,
                visited: emitted + excluded,
                emitted,
                excluded,
            }
        })
        .collect()
}

/// Resolution rows with no row and ledgers that close.
pub fn no_resolutions() -> ResolutionRows {
    ResolutionRows {
        ledgers: closing(core::iter::empty(), 0),
        ..ResolutionRows::default()
    }
}

/// Lock rows of a producer that does not report locks.
pub fn no_locks() -> libcpg_rust_fact_wire::locks::LockRows {
    libcpg_rust_fact_wire::locks::LockRows::default()
}

/// Loan rows with no row and ledgers that close.
pub fn no_loans() -> LoanRows {
    LoanRows {
        ledgers: closing(core::iter::empty(), 0),
        ..LoanRows::default()
    }
}
