//! Producer receipt for one published fact artifact.
//!
//! A published fact file is a fixed 144-byte receipt followed by the canonical
//! wire bytes. The receipt binds those wire bytes to the worker binary that
//! produced them, to the source bytes they describe, and to the unit identity
//! in the wire header. This module builds and checks that receipt at the byte
//! level. It reads no file, links no compiler, and performs no decoding of the
//! wire rows: a caller decodes the returned wire bytes with [`crate::decode`]
//! or [`crate::control::decode`].
//!
//! A successful check proves byte integrity against values the caller
//! supplied. It does not authenticate the producer: the caller must obtain
//! the expected worker digest from a source it trusts.
//!
//! The acceptance rule is modelled in `formal/rocq/RustFactsReceipt.v`
//! (invariants R0 to R4).

use sha2::{Digest, Sha256};

/// First eight bytes of every receipt.
pub const RECEIPT_MAGIC: &[u8; 8] = b"LCPGRP1\0";
/// The only receipt version.
pub const RECEIPT_VERSION: u16 = 1;
/// Length in bytes of the fixed receipt that precedes the wire bytes.
pub const RECEIPT_HEADER_BYTES: usize = 144;
/// Length in bytes of the wire header; shorter wire bytes cannot be an artifact.
pub const WIRE_HEADER_BYTES: usize = 96;

const WORKER: core::ops::Range<usize> = 16..48;
const SOURCE: core::ops::Range<usize> = 48..80;
const WIRE: core::ops::Range<usize> = 80..112;
const UNIT: core::ops::Range<usize> = 112..144;
const WIRE_UNIT: core::ops::Range<usize> = 64..96;

/// Which fact profile a published file carries; it fixes the file-name suffix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// LCPGRF1 v1 Copy/Move site facts.
    FirstSite,
    /// LCPGRF1 v2 control-flow facts.
    Control,
    /// LCPGRF1 minor-1 place-use facts (field paths and borrows).
    Use,
}

impl Profile {
    /// Suffix of a published file of this profile.
    #[must_use]
    pub const fn file_suffix(self) -> &'static str {
        match self {
            Self::FirstSite => ".complete",
            Self::Control => ".control.complete",
            Self::Use => ".use.complete",
        }
    }
}

/// The first reason a receipt was refused, in check order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiptError {
    /// The wire bytes are shorter than a wire header or longer than the bound.
    WireLength,
    /// The receipt buffer could not be allocated.
    Allocation,
    /// The file is shorter than a receipt plus a wire header.
    Truncated,
    /// The magic bytes are not [`RECEIPT_MAGIC`].
    Magic,
    /// The version is not [`RECEIPT_VERSION`].
    Version,
    /// The declared header length is not [`RECEIPT_HEADER_BYTES`].
    HeaderLength,
    /// The declared wire length is not the number of bytes after the header.
    DeclaredWireLength,
    /// The worker digest is not the one the caller expected.
    Worker,
    /// The source digest is not the digest of the caller's source bytes.
    Source,
    /// The wire digest is not the digest of the wire bytes.
    WireDigest,
    /// The unit identity is not the one in the wire header.
    UnitIdentity,
}

impl core::fmt::Display for ReceiptError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(match self {
            Self::WireLength => "wire bytes are outside the admitted length bounds",
            Self::Allocation => "the receipt buffer could not be allocated",
            Self::Truncated => "the file is shorter than a receipt and a wire header",
            Self::Magic => "the receipt magic is wrong",
            Self::Version => "the receipt version is unsupported",
            Self::HeaderLength => "the declared receipt header length is wrong",
            Self::DeclaredWireLength => "the declared wire length disagrees with the file",
            Self::Worker => "the receipt names a different worker binary",
            Self::Source => "the receipt names different source bytes",
            Self::WireDigest => "the wire bytes do not match the receipt digest",
            Self::UnitIdentity => "the receipt and the wire header name different units",
        })
    }
}

impl std::error::Error for ReceiptError {}

/// A checked receipt and the wire bytes it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt<'a> {
    /// SHA-256 of the worker binary, equal to the caller's expected value.
    pub worker_sha256: [u8; 32],
    /// SHA-256 of the source bytes, equal to the digest of the caller's bytes.
    pub source_sha256: [u8; 32],
    /// SHA-256 of [`Self::wire`].
    pub wire_sha256: [u8; 32],
    /// Unit identity carried by both the receipt and the wire header.
    pub unit_identity: [u8; 32],
    /// The canonical wire bytes that follow the receipt. Not yet decoded.
    pub wire: &'a [u8],
}

/// SHA-256 of `bytes`: the digest used for every receipt field.
#[must_use]
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn array(bytes: &[u8]) -> [u8; 32] {
    let mut output = [0_u8; 32];
    output.copy_from_slice(bytes);
    output
}

/// Builds the published file bytes: a receipt followed by `wire`.
///
/// `max_wire_bytes` is the caller's admission bound on the wire length.
pub fn encode_receipt(
    wire: &[u8],
    source: &[u8],
    worker_sha256: [u8; 32],
    max_wire_bytes: usize,
) -> Result<Vec<u8>, ReceiptError> {
    let declared = u32::try_from(wire.len()).map_err(|_| ReceiptError::WireLength)?;
    if wire.len() < WIRE_HEADER_BYTES || wire.len() > max_wire_bytes {
        return Err(ReceiptError::WireLength);
    }
    let mut output = Vec::new();
    output
        .try_reserve_exact(RECEIPT_HEADER_BYTES + wire.len())
        .map_err(|_| ReceiptError::Allocation)?;
    output.extend_from_slice(RECEIPT_MAGIC);
    output.extend_from_slice(&RECEIPT_VERSION.to_le_bytes());
    output.extend_from_slice(&(RECEIPT_HEADER_BYTES as u16).to_le_bytes());
    output.extend_from_slice(&declared.to_le_bytes());
    output.extend_from_slice(&worker_sha256);
    output.extend_from_slice(&sha256(source));
    output.extend_from_slice(&sha256(wire));
    output.extend_from_slice(&wire[WIRE_UNIT]);
    output.extend_from_slice(wire);
    Ok(output)
}

/// Checks published file bytes against the caller's source bytes and the
/// worker digest the caller expects.
///
/// Returns the receipt fields and the wire bytes when every field agrees, and
/// the first disagreement otherwise. The wire rows are not decoded here.
///
/// ```
/// use libcpg_rust_fact_wire::receipt::{check_receipt, encode_receipt};
///
/// fn round_trip() -> Result<(), Box<dyn std::error::Error>> {
///     let wire = vec![7_u8; 96]; // stands in for one canonical artifact
///     let source = b"fn main() {}\n";
///     let worker_sha256 = [1_u8; 32]; // SHA-256 of the driver executable
///     let file = encode_receipt(&wire, source, worker_sha256, 4 << 20)?;
///     let receipt = check_receipt(&file, source, worker_sha256, 4 << 20)?;
///     assert_eq!(receipt.wire, wire.as_slice());
///     assert!(check_receipt(&file, b"fn main() { }\n", worker_sha256, 4 << 20).is_err());
///     Ok(())
/// }
/// round_trip().expect("receipt round trip");
/// ```
pub fn check_receipt<'a>(
    bytes: &'a [u8],
    source: &[u8],
    expected_worker_sha256: [u8; 32],
    max_wire_bytes: usize,
) -> Result<Receipt<'a>, ReceiptError> {
    if bytes.len() < RECEIPT_HEADER_BYTES + WIRE_HEADER_BYTES {
        return Err(ReceiptError::Truncated);
    }
    let (header, wire) = bytes.split_at(RECEIPT_HEADER_BYTES);
    if wire.len() > max_wire_bytes {
        return Err(ReceiptError::WireLength);
    }
    if header[..8] != RECEIPT_MAGIC[..] {
        return Err(ReceiptError::Magic);
    }
    if header[8..10] != RECEIPT_VERSION.to_le_bytes() {
        return Err(ReceiptError::Version);
    }
    if header[10..12] != (RECEIPT_HEADER_BYTES as u16).to_le_bytes() {
        return Err(ReceiptError::HeaderLength);
    }
    let declared = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
    if usize::try_from(declared).ok() != Some(wire.len()) {
        return Err(ReceiptError::DeclaredWireLength);
    }
    if header[WORKER] != expected_worker_sha256 {
        return Err(ReceiptError::Worker);
    }
    let source_sha256 = sha256(source);
    if header[SOURCE] != source_sha256 {
        return Err(ReceiptError::Source);
    }
    let wire_sha256 = sha256(wire);
    if header[WIRE] != wire_sha256 {
        return Err(ReceiptError::WireDigest);
    }
    if header[UNIT] != wire[WIRE_UNIT] {
        return Err(ReceiptError::UnitIdentity);
    }
    Ok(Receipt {
        worker_sha256: expected_worker_sha256,
        source_sha256,
        wire_sha256,
        unit_identity: array(&header[UNIT]),
        wire,
    })
}

/// File name under which an artifact with this unit identity is published:
/// the lower-case hexadecimal identity followed by the profile suffix.
#[must_use]
pub fn published_file_name(unit_identity: &[u8; 32], profile: Profile) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let suffix = profile.file_suffix();
    let mut name = String::with_capacity(64 + suffix.len());
    for byte in unit_identity {
        name.push(char::from(HEX[usize::from(byte >> 4)]));
        name.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    name.push_str(suffix);
    name
}
