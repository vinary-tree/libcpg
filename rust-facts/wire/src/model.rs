//! Flat, owned wire rows. These are integrity-checked data, not producer authority.

/// Every call must provide an explicit admission budget. There is no unbounded default.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub artifact_bytes: usize,
    pub frames: usize,
    pub inputs: usize,
    pub sources: usize,
    pub bodies: usize,
    pub sites: usize,
    pub extensions: usize,
    pub label_bytes: usize,
    pub value_bytes: usize,
    pub extension_bytes: usize,
    pub total_source_bytes: usize,
}

impl Limits {
    /// A deliberately small local-test budget; production callers must qualify their own.
    #[must_use]
    pub const fn local_test() -> Self {
        Self {
            artifact_bytes: 4 * 1024 * 1024,
            frames: 32_768,
            inputs: 4_096,
            sources: 1,
            bodies: 4_096,
            sites: 16_384,
            extensions: 32,
            label_bytes: 4_096,
            value_bytes: 65_536,
            extension_bytes: 65_536,
            total_source_bytes: 4 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub kind: u16,
    pub ordinal: u32,
    pub value: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// Arbitrary caller ID on encode; canonical zero-based ID on decode.
    pub id: u32,
    pub sha256: [u8; 32],
    pub byte_length: u64,
    pub path_label: String,
}

/// Trusted source bytes supplied out of band. The codec never reads a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustedSource {
    pub path_label: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Body {
    /// Arbitrary caller ID on encode; canonical zero-based ID on decode.
    pub id: u32,
    pub opaque_def_path_hash: [u8; 16],
    pub diagnostic_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub body_id: u32,
    pub basic_block: u32,
    pub statement_index: u32,
    pub operand_index: u32,
    pub local_id: u32,
    pub source_id: u32,
    pub start_byte: u64,
    pub end_byte: u64,
    /// 1 = Copy, 2 = Move.
    pub relation: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ledger {
    pub body_id: u32,
    pub visited_eligible: u64,
    pub emitted_rows: u64,
    pub excluded_scanned_use_sites: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extension {
    pub tag: u16,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifact {
    pub minor: u16,
    pub inputs: Vec<Input>,
    pub sources: Vec<Source>,
    pub bodies: Vec<Body>,
    pub sites: Vec<Site>,
    pub ledgers: Vec<Ledger>,
    pub extensions: Vec<Extension>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Limit(&'static str),
    Truncated,
    Overflow,
    UnsupportedSchema,
    Malformed(&'static str),
    NonCanonical,
    Integrity(&'static str),
    SourceMismatch,
    Incomplete,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}
