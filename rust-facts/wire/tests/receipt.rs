//! Property tests extracted from `formal/rocq/RustFactsReceipt.v` (R0 to R4).
//! Each compares the production receipt check with an independently written
//! predicate over the same bytes.

use libcpg_rust_fact_wire::receipt::{
    Profile, RECEIPT_HEADER_BYTES, RECEIPT_MAGIC, ReceiptError, WIRE_HEADER_BYTES, check_receipt,
    encode_receipt, published_file_name,
};
use proptest::prelude::*;
use sha2::{Digest, Sha256};

const MAX_WIRE: usize = 512;

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Independent statement of validity: every conjunct of the Rocq `Valid`
/// predicate, read straight from the byte layout.
fn independently_valid(bytes: &[u8], source: &[u8], worker: [u8; 32], max_wire: usize) -> bool {
    let Some(wire) = bytes.get(RECEIPT_HEADER_BYTES..) else {
        return false;
    };
    wire.len() >= WIRE_HEADER_BYTES
        && wire.len() <= max_wire
        && bytes[..8] == RECEIPT_MAGIC[..]
        && bytes[8..10] == [1, 0]
        && bytes[10..12] == [144, 0]
        && u32::from_le_bytes(bytes[12..16].try_into().expect("four bytes")) as usize == wire.len()
        && bytes[16..48] == worker
        && bytes[48..80] == sha256(source)
        && bytes[80..112] == sha256(wire)
        && bytes[112..144] == wire[64..96]
}

fn wire_bytes() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), WIRE_HEADER_BYTES..=MAX_WIRE)
}

fn source_bytes() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..64)
}

proptest! {
    #[test]
    fn prop_r0_check_matches_independent_predicate(
        wire in wire_bytes(),
        source in source_bytes(),
        worker in any::<[u8; 32]>(),
        position in any::<prop::sample::Index>(),
        replacement in any::<u8>(),
        truncate in any::<bool>(),
        cut in any::<prop::sample::Index>(),
        max_wire in (WIRE_HEADER_BYTES - 8)..=(MAX_WIRE + 8),
    ) {
        let mut bytes = encode_receipt(&wire, &source, worker, MAX_WIRE).expect("in-bound wire");
        let at = position.index(bytes.len());
        bytes[at] = replacement;
        if truncate {
            bytes.truncate(cut.index(bytes.len() + 1));
        }
        let accepted = check_receipt(&bytes, &source, worker, max_wire).is_ok();
        prop_assert_eq!(accepted, independently_valid(&bytes, &source, worker, max_wire));
    }

    #[test]
    fn prop_r1_encoded_receipt_is_accepted(
        wire in wire_bytes(),
        source in source_bytes(),
        worker in any::<[u8; 32]>(),
    ) {
        let bytes = encode_receipt(&wire, &source, worker, MAX_WIRE).expect("in-bound wire");
        prop_assert_eq!(bytes.len(), RECEIPT_HEADER_BYTES + wire.len());
        let receipt = check_receipt(&bytes, &source, worker, MAX_WIRE).expect("round trip");
        prop_assert_eq!(receipt.wire, wire.as_slice());
    }

    #[test]
    fn prop_r2_accepted_receipt_binds_every_field(
        wire in wire_bytes(),
        source in source_bytes(),
        worker in any::<[u8; 32]>(),
    ) {
        let bytes = encode_receipt(&wire, &source, worker, MAX_WIRE).expect("in-bound wire");
        let receipt = check_receipt(&bytes, &source, worker, MAX_WIRE).expect("round trip");
        prop_assert_eq!(receipt.worker_sha256, worker);
        prop_assert_eq!(receipt.source_sha256, sha256(&source));
        prop_assert_eq!(receipt.wire_sha256, sha256(&wire));
        prop_assert_eq!(&receipt.unit_identity[..], &wire[64..96]);
        let name = published_file_name(&receipt.unit_identity, Profile::FirstSite);
        prop_assert_eq!(name.len(), 64 + ".complete".len());
        prop_assert!(name[..64].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    }

    #[test]
    fn prop_r3_any_single_field_change_is_refused(
        wire in wire_bytes(),
        source in source_bytes(),
        worker in any::<[u8; 32]>(),
        position in any::<prop::sample::Index>(),
        flip in 1u8..=255,
        other_worker in any::<[u8; 32]>(),
        extra in any::<u8>(),
    ) {
        let bytes = encode_receipt(&wire, &source, worker, MAX_WIRE).expect("in-bound wire");
        // Any changed byte, in the header or in the wire, is refused.
        let mut changed = bytes.clone();
        let at = position.index(changed.len());
        changed[at] ^= flip;
        prop_assert!(check_receipt(&changed, &source, worker, MAX_WIRE).is_err());
        // A different expected worker is refused.
        if other_worker != worker {
            prop_assert_eq!(
                check_receipt(&bytes, &source, other_worker, MAX_WIRE),
                Err(ReceiptError::Worker)
            );
        }
        // Different source bytes are refused.
        let mut other_source = source.clone();
        other_source.push(extra);
        prop_assert_eq!(
            check_receipt(&bytes, &other_source, worker, MAX_WIRE),
            Err(ReceiptError::Source)
        );
    }

    #[test]
    fn prop_r4_wire_length_outside_bounds_is_refused(
        short in prop::collection::vec(any::<u8>(), 0..WIRE_HEADER_BYTES),
        wire in wire_bytes(),
        source in source_bytes(),
        worker in any::<[u8; 32]>(),
    ) {
        prop_assert_eq!(
            encode_receipt(&short, &source, worker, MAX_WIRE),
            Err(ReceiptError::WireLength)
        );
        prop_assert_eq!(
            encode_receipt(&wire, &source, worker, wire.len() - 1),
            Err(ReceiptError::WireLength)
        );
        let bytes = encode_receipt(&wire, &source, worker, MAX_WIRE).expect("in-bound wire");
        prop_assert_eq!(
            check_receipt(&bytes, &source, worker, wire.len() - 1),
            Err(ReceiptError::WireLength)
        );
        let mut header_only = bytes[..RECEIPT_HEADER_BYTES].to_vec();
        header_only.extend_from_slice(&short);
        prop_assert_eq!(
            check_receipt(&header_only, &source, worker, MAX_WIRE),
            Err(ReceiptError::Truncated)
        );
    }
}

#[test]
fn published_file_names_carry_the_profile_suffix() {
    let identity = [0xab_u8; 32];
    assert_eq!(
        published_file_name(&identity, Profile::FirstSite),
        format!("{}.complete", "ab".repeat(32))
    );
    assert_eq!(
        published_file_name(&identity, Profile::Control),
        format!("{}.control.complete", "ab".repeat(32))
    );
}
