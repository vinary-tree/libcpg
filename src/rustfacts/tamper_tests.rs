//! A published fact file that was changed after publication is refused.
//!
//! The receipt in front of a fact file carries the SHA-256 of the bytes
//! that follow it, of the source, and of the driver. These tests change a
//! committed file in every single-byte way and require ingestion to
//! refuse each result. See
//! `docs/components/rust-facts/compatibility-and-security.md`.

use super::tests::fixture_policy;
use super::*;

const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/place_use.rs";
const SOURCE: &str = include_str!("../../tests/fixtures/rust-facts/place_use.rs");
const FILE: &[u8] = include_bytes!("../../tests/fixtures/rust-facts/place_use.use.complete");

fn policy() -> UseIngestPolicy {
    UseIngestPolicy {
        expected_worker_sha256: fixture_policy().expected_worker_sha256,
        limits: UseWireLimits::local_test(),
    }
}

fn accepted(file: &[u8], source: &[u8], label: &str, policy: &UseIngestPolicy) -> bool {
    ingest_published_uses(file, source, label, policy).is_ok()
}

#[test]
fn the_unchanged_file_is_accepted() {
    assert!(accepted(FILE, SOURCE.as_bytes(), LABEL, &policy()));
}

#[test]
fn a_file_with_any_one_bit_changed_is_refused() {
    let policy = policy();
    let mut file = FILE.to_vec();
    // One bit in every byte, the bit chosen by the byte's position so that
    // all eight are used.
    for index in 0..file.len() {
        let bit = 1_u8 << (index % 8);
        file[index] ^= bit;
        assert!(
            !accepted(&file, SOURCE.as_bytes(), LABEL, &policy),
            "byte {index} was changed and the file was still accepted"
        );
        file[index] ^= bit;
    }
    assert_eq!(file, FILE);
}

#[test]
fn a_shortened_or_lengthened_file_is_refused() {
    let policy = policy();
    // Every length from nothing to one byte short, in steps that keep the
    // test quick but include each of the first and last 512 lengths.
    let lengths = (0..FILE.len())
        .filter(|length| *length < 512 || FILE.len() - *length <= 512 || length % 61 == 0);
    for length in lengths {
        assert!(
            !accepted(&FILE[..length], SOURCE.as_bytes(), LABEL, &policy),
            "the first {length} bytes were accepted"
        );
    }
    let mut longer = FILE.to_vec();
    longer.push(0);
    assert!(!accepted(&longer, SOURCE.as_bytes(), LABEL, &policy));
}

#[test]
fn another_source_label_or_driver_is_refused() {
    let policy = policy();
    // The source text with one byte changed.
    let mut source = SOURCE.as_bytes().to_vec();
    let last = source.len() - 1;
    source[last] ^= 1;
    assert!(!accepted(FILE, &source, LABEL, &policy));
    // The right text under another path.
    assert!(!accepted(
        FILE,
        SOURCE.as_bytes(),
        "/elsewhere/place_use.rs",
        &policy
    ));
    // A caller that expects a different driver executable.
    let mut other = policy;
    other.expected_worker_sha256[0] ^= 1;
    assert!(!accepted(FILE, SOURCE.as_bytes(), LABEL, &other));
}
