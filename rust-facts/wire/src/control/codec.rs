use super::validate::{Canonical, canonicalize};
use super::{
    Block, ControlArtifact, ControlLedger, ControlLimits, CountPair, Edge, Scope, SpanFrame,
    Statement, Terminator,
};
use crate::{Error, Reader, TrustedSource, append, cap, digest, frame, u16le, u32le, u64le};

const MAGIC_V2: &[u8; 8] = b"LCPGRF2\0";
const HEADER: usize = 96;

fn limit() -> Error {
    Error::Limit("allocation")
}

fn preflight_encode(
    a: &ControlArtifact,
    trusted: &[TrustedSource],
    limits: &ControlLimits,
) -> Result<(), Error> {
    let v1 = &limits.base;
    if a.base.minor != 0
        || !a.base.extensions.is_empty()
        || a.base.sources.len() != 1
        || trusted.len() != 1
    {
        return Err(Error::UnsupportedSchema);
    }
    // The v2 wire contract reserves this value for absent optional IDs. V1
    // accepts it as an ordinary ID, so enforce the stricter v2 rule here.
    if a.base.sources[0].id == u32::MAX
        || a.base.bodies.iter().any(|b| b.id == u32::MAX)
        || a.base
            .sites
            .iter()
            .any(|s| s.body_id == u32::MAX || s.source_id == u32::MAX || s.local_id == u32::MAX)
        || a.span_frames.iter().any(|s| s.source_id == Some(u32::MAX))
    {
        return Err(Error::Malformed("absent required ID"));
    }
    for (actual, maximum, name) in [
        (a.base.inputs.len(), v1.inputs, "inputs"),
        (a.base.bodies.len(), v1.bodies, "bodies"),
        (a.base.sites.len(), v1.sites, "sites"),
        (a.base.ledgers.len(), v1.bodies, "site ledgers"),
        (a.scopes.len(), limits.scopes, "scopes"),
        (a.blocks.len(), limits.blocks, "blocks"),
        (a.statements.len(), limits.statements, "statements"),
        (a.terminators.len(), limits.terminators, "terminators"),
        (a.edges.len(), limits.edges, "edges"),
        (a.span_frames.len(), limits.span_frames, "span frames"),
        (a.control_ledgers.len(), v1.bodies, "control ledgers"),
    ] {
        cap(actual, maximum, name)?;
    }
    for i in &a.base.inputs {
        cap(i.value.len(), v1.value_bytes, "input value")?;
    }
    for s in &a.base.sources {
        cap(s.path_label.len(), v1.label_bytes, "source label")?;
        cap(
            usize::try_from(s.byte_length).map_err(|_| Error::Overflow)?,
            v1.total_source_bytes,
            "source bytes",
        )?;
    }
    for b in &a.base.bodies {
        cap(b.diagnostic_name.len(), v1.label_bytes, "body label")?;
    }
    cap(
        trusted[0].path_label.len(),
        v1.label_bytes,
        "trusted source label",
    )?;
    cap(
        trusted[0].bytes.len(),
        v1.total_source_bytes,
        "trusted source bytes",
    )?;
    let mut labels = 0_usize;
    for span in &a.span_frames {
        cap(span.label.len(), limits.span_label_bytes, "span label")?;
        labels = labels
            .checked_add(span.label.len())
            .ok_or(Error::Overflow)?;
        cap(labels, limits.total_span_label_bytes, "span labels")?;
    }
    Ok(())
}

fn checked_frame_count(
    a: &ControlArtifact,
    c: &Canonical,
    base_frames: usize,
    limits: &ControlLimits,
) -> Result<usize, Error> {
    let mut n = base_frames.checked_add(4).ok_or(Error::Overflow)?; // three domains and COMMIT
    for count in [
        c.scopes.len(),
        c.blocks.len(),
        c.statements.len(),
        c.terminators.len(),
        c.edges.len(),
        c.spans.len(),
        c.ledgers.len(),
    ] {
        n = n.checked_add(count).ok_or(Error::Overflow)?;
    }
    if !a.base.extensions.is_empty() {
        return Err(Error::UnsupportedSchema);
    }
    cap(n, limits.base.frames, "frames")?;
    Ok(n)
}

fn input_frame_count(a: &ControlArtifact, limits: &ControlLimits) -> Result<usize, Error> {
    let mut n = 4_usize; // three required domains and terminal COMMIT
    for count in [
        a.base.inputs.len(),
        a.base.sources.len(),
        a.base.bodies.len(),
        a.base.sites.len(),
        a.base.ledgers.len(),
        a.scopes.len(),
        a.blocks.len(),
        a.statements.len(),
        a.terminators.len(),
        a.edges.len(),
        a.span_frames.len(),
        a.control_ledgers.len(),
    ] {
        n = n.checked_add(count).ok_or(Error::Overflow)?;
    }
    cap(n, limits.base.frames, "frames")?;
    Ok(n)
}

fn memory_guard(a: &ControlArtifact, frames: usize, limits: &ControlLimits) -> Result<(), Error> {
    let mut r = 0_usize;
    macro_rules! charge {
        ($v:expr, $t:ty) => {{
            r = r
                .checked_add(
                    $v.capacity()
                        .checked_mul(core::mem::size_of::<$t>())
                        .ok_or(Error::Overflow)?,
                )
                .ok_or(Error::Overflow)?;
        }};
    }
    charge!(a.base.inputs, crate::Input);
    charge!(a.base.sources, crate::Source);
    charge!(a.base.bodies, crate::Body);
    charge!(a.base.sites, crate::Site);
    charge!(a.base.ledgers, crate::Ledger);
    charge!(a.scopes, Scope);
    charge!(a.blocks, Block);
    charge!(a.statements, Statement);
    charge!(a.terminators, Terminator);
    charge!(a.edges, Edge);
    charge!(a.span_frames, SpanFrame);
    charge!(a.control_ledgers, ControlLedger);
    let mut labels = 0_usize;
    for row in &a.span_frames {
        labels = labels
            .checked_add(row.label.capacity())
            .ok_or(Error::Overflow)?;
    }
    for row in &a.base.inputs {
        labels = labels
            .checked_add(row.value.capacity())
            .ok_or(Error::Overflow)?;
    }
    for row in &a.base.sources {
        labels = labels
            .checked_add(row.path_label.capacity())
            .ok_or(Error::Overflow)?;
    }
    for row in &a.base.bodies {
        labels = labels
            .checked_add(row.diagnostic_name.capacity())
            .ok_or(Error::Overflow)?;
    }
    r = r.checked_add(labels).ok_or(Error::Overflow)?;
    let a_bytes = limits.base.artifact_bytes;
    let m = a_bytes
        .checked_mul(3)
        .and_then(|v| r.checked_mul(4).and_then(|x| v.checked_add(x)))
        .and_then(|v| frames.checked_mul(32).and_then(|x| v.checked_add(x)))
        .and_then(|v| v.checked_add(limits.base.total_source_bytes))
        .and_then(|v| v.checked_add(64 * 1024 * 1024))
        .ok_or(Error::Overflow)?;
    cap(m, limits.admitted_memory_bytes, "admitted peak memory")
}

struct BasePrefix<'a> {
    frames: &'a [u8],
    unit: [u8; 32],
    manifest: [u8; 32],
    count: usize,
}

fn base_prefix<'a>(bytes: &'a [u8], limits: &ControlLimits) -> Result<BasePrefix<'a>, Error> {
    if bytes.len() < HEADER || &bytes[..8] != b"LCPGRF1\0" {
        return Err(Error::UnsupportedSchema);
    }
    let frame_count =
        u32::from_le_bytes(bytes[24..28].try_into().map_err(|_| Error::Truncated)?) as usize;
    let unit: [u8; 32] = bytes[64..96].try_into().map_err(|_| Error::Truncated)?;
    let mut reader = Reader::new(&bytes[HEADER..]);
    let mut commit = None;
    for _ in 0..frame_count {
        let at = reader.at;
        let tag = reader.u16()?;
        let _flags = reader.u16()?;
        let n = usize::try_from(reader.u32()?).map_err(|_| Error::Overflow)?;
        let data = reader.take(n)?;
        if tag == 6 {
            commit = Some((at, data));
        }
    }
    reader.finish()?;
    let Some((at, commit)) = commit else {
        return Err(Error::Incomplete);
    };
    if commit.len() != 128 || frame_count == 0 {
        return Err(Error::UnsupportedSchema);
    }
    let manifest = commit[32..64].try_into().map_err(|_| Error::Truncated)?;
    cap(at, limits.base.artifact_bytes, "base prefix")?;
    Ok(BasePrefix {
        frames: &bytes[HEADER..HEADER + at],
        unit,
        manifest,
        count: frame_count - 1,
    })
}

fn push_frame<F: FnOnce(&mut Vec<u8>) -> Result<(), Error>>(
    payload: &mut Vec<u8>,
    scratch: &mut Vec<u8>,
    tag: u16,
    limit: usize,
    fill: F,
) -> Result<(), Error> {
    scratch.clear();
    fill(scratch)?;
    frame(payload, tag, 1, scratch, limit)
}

fn append_rows(
    payload: &mut Vec<u8>,
    c: &Canonical,
    site_count: usize,
    limit: usize,
) -> Result<(), Error> {
    let mut p = Vec::new();
    p.try_reserve_exact(320)
        .map_err(|_| Error::Limit("allocation"))?;
    let domain_counts = [
        (1_u16, site_count),
        (
            2,
            c.blocks.len() + c.statements.len() + c.terminators.len() + c.edges.len(),
        ),
        (3, c.scopes.len() + c.spans.len()),
    ];
    for (domain, count) in domain_counts {
        push_frame(payload, &mut p, 7, limit, |p| {
            u16le(p, domain, limit)?;
            u16le(p, 1, limit)?;
            u16le(p, 1, limit)?;
            u16le(p, 0, limit)?;
            u64le(p, u64::try_from(count).map_err(|_| Error::Overflow)?, limit)
        })?;
    }
    for s in &c.scopes {
        push_frame(payload, &mut p, 8, limit, |p| {
            u32le(p, s.body, limit)?;
            u32le(p, s.scope, limit)?;
            u32le(p, s.parent_scope.unwrap_or(u32::MAX), limit)?;
            u16le(p, u16::from(s.inlined), limit)?;
            u16le(p, 0, limit)
        })?;
    }
    for b in &c.blocks {
        push_frame(payload, &mut p, 9, limit, |p| {
            u32le(p, b.body, limit)?;
            u32le(p, b.block, limit)?;
            u32le(p, b.statement_count, limit)?;
            append(p, &[u8::from(b.is_cleanup), 0, 0, 0], limit)
        })?;
    }
    for s in &c.statements {
        push_frame(payload, &mut p, 10, limit, |p| {
            u32le(p, s.body, limit)?;
            u32le(p, s.block, limit)?;
            u32le(p, s.index, limit)?;
            u16le(p, s.kind, limit)?;
            u16le(p, 0, limit)?;
            u32le(p, s.source_scope, limit)
        })?;
    }
    for t in &c.terminators {
        push_frame(payload, &mut p, 11, limit, |p| {
            u32le(p, t.body, limit)?;
            u32le(p, t.block, limit)?;
            u16le(p, t.kind, limit)?;
            u16le(p, t.term_flags, limit)?;
            u32le(p, t.source_scope, limit)?;
            append(
                p,
                &[
                    t.call_class,
                    t.unwind_action,
                    t.assert_expected,
                    t.switch_type,
                    t.switch_bits,
                    0,
                    0,
                    0,
                ],
                limit,
            )?;
            append(p, &t.declared_fn_def_hash, limit)?;
            u32le(p, t.observed_target_count, limit)
        })?;
    }
    for e in &c.edges {
        push_frame(payload, &mut p, 12, limit, |p| {
            u32le(p, e.body, limit)?;
            u32le(p, e.from_block, limit)?;
            u32le(p, e.ordinal, limit)?;
            u32le(p, e.target_block, limit)?;
            u16le(p, e.role, limit)?;
            u16le(p, u16::from(e.operational), limit)?;
            append(p, &e.switch_value, limit)
        })?;
    }
    for s in &c.spans {
        push_frame(payload, &mut p, 13, limit, |p| {
            u32le(p, s.body, limit)?;
            append(p, &[s.owner_kind, s.span_state], limit)?;
            u16le(p, s.depth, limit)?;
            u32le(p, s.primary, limit)?;
            u32le(p, s.secondary, limit)?;
            u32le(p, s.source_id.unwrap_or(u32::MAX), limit)?;
            u64le(p, s.start, limit)?;
            u64le(p, s.end, limit)?;
            u16le(p, s.expansion_kind, limit)?;
            u16le(
                p,
                u16::try_from(s.label.len()).map_err(|_| Error::Overflow)?,
                limit,
            )?;
            append(p, s.label.as_bytes(), limit)
        })?;
    }
    for l in &c.ledgers {
        push_frame(payload, &mut p, 14, limit, |p| {
            u32le(p, l.body, limit)?;
            u16le(p, 1, limit)?;
            u16le(p, 1, limit)?;
            for pair in [
                l.scopes,
                l.blocks,
                l.statements,
                l.terminators,
                l.edges,
                l.span_frames,
            ] {
                u64le(p, pair.visited, limit)?;
                u64le(p, pair.emitted, limit)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// Encode complete v2 control rows. This reuses the exact v1 core-row encoder;
/// a successful result is data integrity, not producer or compiler authority.
pub fn encode(
    a: &ControlArtifact,
    trusted: &[TrustedSource],
    limits: &ControlLimits,
) -> Result<Vec<u8>, Error> {
    preflight_encode(a, trusted, limits)?;
    let anticipated_frames = input_frame_count(a, limits)?;
    memory_guard(a, anticipated_frames, limits)?;
    let c = canonicalize(a, limits)?;
    let base = crate::encode(&a.base, trusted, &limits.base)?;
    let prefix = base_prefix(&base, limits)?;
    let frames = checked_frame_count(a, &c, prefix.count, limits)?;
    if frames != anticipated_frames {
        return Err(Error::Incomplete);
    }
    let mut payload = Vec::new();
    append(&mut payload, prefix.frames, limits.base.artifact_bytes)?;
    append_rows(
        &mut payload,
        &c,
        a.base.sites.len(),
        limits.base.artifact_bytes,
    )?;
    let mut commit = Vec::new();
    commit.try_reserve_exact(176).map_err(|_| limit())?;
    append(&mut commit, &prefix.unit, limits.base.artifact_bytes)?;
    append(&mut commit, &prefix.manifest, limits.base.artifact_bytes)?;
    u32le(&mut commit, 0, limits.base.artifact_bytes)?;
    u16le(&mut commit, 1, limits.base.artifact_bytes)?;
    u16le(&mut commit, 0, limits.base.artifact_bytes)?;
    for n in [
        a.base.inputs.len(),
        a.base.sources.len(),
        a.base.bodies.len(),
        a.base.sites.len(),
        a.base.ledgers.len(),
        3,
        c.scopes.len(),
        c.blocks.len(),
        c.statements.len(),
        c.terminators.len(),
        c.edges.len(),
        c.spans.len(),
        c.ledgers.len(),
    ] {
        u64le(
            &mut commit,
            u64::try_from(n).map_err(|_| Error::Overflow)?,
            limits.base.artifact_bytes,
        )?;
    }
    if commit.len() != 176 {
        return Err(Error::Malformed("v2 commit layout"));
    }
    frame(&mut payload, 6, 1, &commit, limits.base.artifact_bytes)?;
    let mut out = Vec::new();
    out.try_reserve_exact(HEADER.checked_add(payload.len()).ok_or(Error::Overflow)?)
        .map_err(|_| limit())?;
    append(&mut out, MAGIC_V2, limits.base.artifact_bytes)?;
    u16le(&mut out, 2, limits.base.artifact_bytes)?;
    u16le(&mut out, 0, limits.base.artifact_bytes)?;
    u32le(&mut out, 96, limits.base.artifact_bytes)?;
    u64le(
        &mut out,
        u64::try_from(payload.len()).map_err(|_| Error::Overflow)?,
        limits.base.artifact_bytes,
    )?;
    u32le(
        &mut out,
        u32::try_from(frames).map_err(|_| Error::Overflow)?,
        limits.base.artifact_bytes,
    )?;
    u32le(&mut out, 0, limits.base.artifact_bytes)?;
    append(&mut out, &digest(&[&payload]), limits.base.artifact_bytes)?;
    append(&mut out, &prefix.unit, limits.base.artifact_bytes)?;
    append(&mut out, &payload, limits.base.artifact_bytes)?;
    Ok(out)
}

fn parse_pair(r: &mut Reader<'_>) -> Result<CountPair, Error> {
    Ok(CountPair {
        visited: r.u64()?,
        emitted: r.u64()?,
    })
}

/// Count and budget *all* frames before allocating a row vector or hashing a
/// caller-supplied source. Payload bytes conservatively cover variable values.
fn preflight_decode(
    payload: &[u8],
    frame_count: usize,
    limits: &ControlLimits,
) -> Result<[usize; 15], Error> {
    let mut counts = [0_usize; 15];
    let mut reader = Reader::new(payload);
    let mut label_bytes = 0_usize;
    for _ in 0..frame_count {
        let tag = usize::from(reader.u16()?);
        reader.u16()?;
        let len = usize::try_from(reader.u32()?).map_err(|_| Error::Overflow)?;
        let data = reader.take(len)?;
        if !(1..=14).contains(&tag) {
            return Err(Error::UnsupportedSchema);
        }
        counts[tag] = counts[tag].checked_add(1).ok_or(Error::Overflow)?;
        if tag == 13 {
            if len < 40 {
                return Err(Error::UnsupportedSchema);
            }
            let n = usize::from(u16::from_le_bytes(
                data[38..40].try_into().map_err(|_| Error::Truncated)?,
            ));
            cap(n, limits.span_label_bytes, "span label")?;
            label_bytes = label_bytes.checked_add(n).ok_or(Error::Overflow)?;
            cap(label_bytes, limits.total_span_label_bytes, "span labels")?;
        }
    }
    reader.finish()?;
    for (tag, maximum) in [
        (1, limits.base.inputs),
        (2, limits.base.sources),
        (3, limits.base.bodies),
        (4, limits.base.sites),
        (5, limits.base.bodies),
        (6, 1),
        (7, 3),
        (8, limits.scopes),
        (9, limits.blocks),
        (10, limits.statements),
        (11, limits.terminators),
        (12, limits.edges),
        (13, limits.span_frames),
        (14, limits.base.bodies),
    ] {
        cap(counts[tag], maximum, "frame rows")?;
    }
    let mut r = payload.len(); // upper bound on all owned variable-length values
    macro_rules! charge {
        ($tag:expr, $t:ty) => {
            r = r
                .checked_add(
                    counts[$tag]
                        .checked_mul(core::mem::size_of::<$t>())
                        .ok_or(Error::Overflow)?,
                )
                .ok_or(Error::Overflow)?;
        };
    }
    charge!(1, crate::Input);
    charge!(2, crate::Source);
    charge!(3, crate::Body);
    charge!(4, crate::Site);
    charge!(5, crate::Ledger);
    charge!(8, Scope);
    charge!(9, Block);
    charge!(10, Statement);
    charge!(11, Terminator);
    charge!(12, Edge);
    charge!(13, SpanFrame);
    charge!(14, ControlLedger);
    let a = limits.base.artifact_bytes;
    let m = a
        .checked_mul(3)
        .and_then(|v| r.checked_mul(4).and_then(|x| v.checked_add(x)))
        .and_then(|v| frame_count.checked_mul(32).and_then(|x| v.checked_add(x)))
        .and_then(|v| v.checked_add(limits.base.total_source_bytes))
        .and_then(|v| v.checked_add(64 * 1024 * 1024))
        .ok_or(Error::Overflow)?;
    cap(m, limits.admitted_memory_bytes, "preflight peak memory")?;
    Ok(counts)
}

fn parse_row(
    tag: u16,
    data: &[u8],
    a: &mut ControlArtifact,
    limits: &ControlLimits,
) -> Result<(), Error> {
    let mut r = Reader::new(data);
    match tag {
        8 => {
            cap(a.scopes.len() + 1, limits.scopes, "scopes")?;
            if data.len() != 16 {
                return Err(Error::UnsupportedSchema);
            }
            let body = r.u32()?;
            let scope = r.u32()?;
            let parent = r.u32()?;
            let flags = r.u16()?;
            if r.u16()? != 0 || flags > 1 {
                return Err(Error::UnsupportedSchema);
            }
            a.scopes.try_reserve(1).map_err(|_| limit())?;
            a.scopes.push(Scope {
                body,
                scope,
                parent_scope: (parent != u32::MAX).then_some(parent),
                inlined: flags == 1,
            });
        }
        9 => {
            cap(a.blocks.len() + 1, limits.blocks, "blocks")?;
            if data.len() != 16 {
                return Err(Error::UnsupportedSchema);
            }
            let body = r.u32()?;
            let block = r.u32()?;
            let statement_count = r.u32()?;
            let flag = r.u8()?;
            if flag > 1 || r.take(3)? != [0, 0, 0] {
                return Err(Error::UnsupportedSchema);
            }
            a.blocks.try_reserve(1).map_err(|_| limit())?;
            a.blocks.push(Block {
                body,
                block,
                statement_count,
                is_cleanup: flag == 1,
            });
        }
        10 => {
            cap(a.statements.len() + 1, limits.statements, "statements")?;
            if data.len() != 20 {
                return Err(Error::UnsupportedSchema);
            }
            let body = r.u32()?;
            let block = r.u32()?;
            let index = r.u32()?;
            let kind = r.u16()?;
            if r.u16()? != 0 {
                return Err(Error::UnsupportedSchema);
            }
            let source_scope = r.u32()?;
            a.statements.try_reserve(1).map_err(|_| limit())?;
            a.statements.push(Statement {
                body,
                block,
                index,
                kind,
                source_scope,
            });
        }
        11 => {
            cap(a.terminators.len() + 1, limits.terminators, "terminators")?;
            if data.len() != 44 {
                return Err(Error::UnsupportedSchema);
            }
            let body = r.u32()?;
            let block = r.u32()?;
            let kind = r.u16()?;
            let term_flags = r.u16()?;
            let source_scope = r.u32()?;
            let call_class = r.u8()?;
            let unwind_action = r.u8()?;
            let assert_expected = r.u8()?;
            let switch_type = r.u8()?;
            let switch_bits = r.u8()?;
            if r.take(3)? != [0, 0, 0] {
                return Err(Error::UnsupportedSchema);
            }
            let declared_fn_def_hash = r.take(16)?.try_into().map_err(|_| Error::Truncated)?;
            let observed_target_count = r.u32()?;
            a.terminators.try_reserve(1).map_err(|_| limit())?;
            a.terminators.push(Terminator {
                body,
                block,
                kind,
                term_flags,
                source_scope,
                call_class,
                unwind_action,
                assert_expected,
                switch_type,
                switch_bits,
                declared_fn_def_hash,
                observed_target_count,
            });
        }
        12 => {
            cap(a.edges.len() + 1, limits.edges, "edges")?;
            if data.len() != 36 {
                return Err(Error::UnsupportedSchema);
            }
            let body = r.u32()?;
            let from_block = r.u32()?;
            let ordinal = r.u32()?;
            let target_block = r.u32()?;
            let role = r.u16()?;
            let flags = r.u16()?;
            if flags > 1 {
                return Err(Error::UnsupportedSchema);
            }
            let switch_value = r.take(16)?.try_into().map_err(|_| Error::Truncated)?;
            a.edges.try_reserve(1).map_err(|_| limit())?;
            a.edges.push(Edge {
                body,
                from_block,
                ordinal,
                target_block,
                role,
                operational: flags == 1,
                switch_value,
            });
        }
        13 => {
            cap(a.span_frames.len() + 1, limits.span_frames, "span frames")?;
            if data.len() < 40 {
                return Err(Error::UnsupportedSchema);
            }
            let body = r.u32()?;
            let owner_kind = r.u8()?;
            let span_state = r.u8()?;
            let depth = r.u16()?;
            let primary = r.u32()?;
            let secondary = r.u32()?;
            let source = r.u32()?;
            let start = r.u64()?;
            let end = r.u64()?;
            let expansion_kind = r.u16()?;
            let label_len = usize::from(r.u16()?);
            cap(label_len, limits.span_label_bytes, "span label")?;
            let bytes = r.take(label_len)?;
            if bytes.contains(&0) {
                return Err(Error::Malformed("span label NUL"));
            }
            let text =
                core::str::from_utf8(bytes).map_err(|_| Error::Malformed("span label UTF8"))?;
            let mut label = String::new();
            label.try_reserve_exact(label_len).map_err(|_| limit())?;
            label.push_str(text);
            a.span_frames.try_reserve(1).map_err(|_| limit())?;
            a.span_frames.push(SpanFrame {
                body,
                owner_kind,
                span_state,
                depth,
                primary,
                secondary,
                source_id: (source != u32::MAX).then_some(source),
                start,
                end,
                expansion_kind,
                label,
            });
        }
        14 => {
            cap(
                a.control_ledgers.len() + 1,
                limits.base.bodies,
                "control ledgers",
            )?;
            if data.len() != 104 {
                return Err(Error::UnsupportedSchema);
            }
            let body = r.u32()?;
            if r.u16()? != 1 || r.u16()? != 1 {
                return Err(Error::UnsupportedSchema);
            }
            let scopes = parse_pair(&mut r)?;
            let blocks = parse_pair(&mut r)?;
            let statements = parse_pair(&mut r)?;
            let terminators = parse_pair(&mut r)?;
            let edges = parse_pair(&mut r)?;
            let span_frames = parse_pair(&mut r)?;
            a.control_ledgers.try_reserve(1).map_err(|_| limit())?;
            a.control_ledgers.push(ControlLedger {
                body,
                scopes,
                blocks,
                statements,
                terminators,
                edges,
                span_frames,
            });
        }
        _ => return Err(Error::UnsupportedSchema),
    }
    r.finish()
}

fn synthetic_v1(
    prefix: &[u8],
    unit: &[u8; 32],
    manifest: &[u8; 32],
    counts: &[u64; 5],
    excluded: u64,
    limits: &ControlLimits,
) -> Result<Vec<u8>, Error> {
    let mut payload = Vec::new();
    append(&mut payload, prefix, limits.base.artifact_bytes)?;
    let mut commit = Vec::new();
    append(&mut commit, unit, limits.base.artifact_bytes)?;
    append(&mut commit, manifest, limits.base.artifact_bytes)?;
    u32le(&mut commit, 0, limits.base.artifact_bytes)?;
    u16le(&mut commit, 1, limits.base.artifact_bytes)?;
    u16le(&mut commit, 1, limits.base.artifact_bytes)?;
    for n in counts {
        u64le(&mut commit, *n, limits.base.artifact_bytes)?;
    }
    u64le(&mut commit, counts[3], limits.base.artifact_bytes)?;
    u64le(&mut commit, excluded, limits.base.artifact_bytes)?;
    frame(&mut payload, 6, 1, &commit, limits.base.artifact_bytes)?;
    let mut out = Vec::new();
    append(&mut out, b"LCPGRF1\0", limits.base.artifact_bytes)?;
    u16le(&mut out, 1, limits.base.artifact_bytes)?;
    u16le(&mut out, 0, limits.base.artifact_bytes)?;
    u32le(&mut out, 96, limits.base.artifact_bytes)?;
    u64le(
        &mut out,
        u64::try_from(payload.len()).map_err(|_| Error::Overflow)?,
        limits.base.artifact_bytes,
    )?;
    let frames = counts
        .iter()
        .try_fold(1_u64, |n, c| n.checked_add(*c).ok_or(Error::Overflow))?;
    u32le(
        &mut out,
        u32::try_from(frames).map_err(|_| Error::Overflow)?,
        limits.base.artifact_bytes,
    )?;
    u32le(&mut out, 0, limits.base.artifact_bytes)?;
    append(&mut out, &digest(&[&payload]), limits.base.artifact_bytes)?;
    append(&mut out, unit, limits.base.artifact_bytes)?;
    append(&mut out, &payload, limits.base.artifact_bytes)?;
    Ok(out)
}

/// Decode only a complete canonical v2 artifact; producer authority is external.
#[inline(never)]
pub fn decode(
    bytes: &[u8],
    trusted: &[TrustedSource],
    limits: &ControlLimits,
) -> Result<ControlArtifact, Error> {
    cap(bytes.len(), limits.base.artifact_bytes, "artifact bytes")?;
    if trusted.len() != 1 {
        return Err(Error::UnsupportedSchema);
    }
    cap(
        trusted[0].bytes.len(),
        limits.base.total_source_bytes,
        "trusted source bytes",
    )?;
    if bytes.len() < HEADER {
        return Err(Error::Truncated);
    }
    let mut h = Reader::new(&bytes[..HEADER]);
    if h.take(8)? != MAGIC_V2 || h.u16()? != 2 || h.u16()? != 0 || h.u32()? != 96 {
        return Err(Error::UnsupportedSchema);
    }
    let payload_len = usize::try_from(h.u64()?).map_err(|_| Error::Overflow)?;
    let frame_count = usize::try_from(h.u32()?).map_err(|_| Error::Overflow)?;
    cap(frame_count, limits.base.frames, "frames")?;
    if h.u32()? != 0 {
        return Err(Error::UnsupportedSchema);
    }
    let payload_digest = h.take(32)?;
    let unit: [u8; 32] = h.take(32)?.try_into().map_err(|_| Error::Truncated)?;
    h.finish()?;
    if HEADER.checked_add(payload_len) != Some(bytes.len()) {
        return Err(Error::Truncated);
    }
    let payload = &bytes[HEADER..];
    if digest(&[payload]) != payload_digest {
        return Err(Error::Integrity("payload"));
    }
    let preflight = preflight_decode(payload, frame_count, limits)?;
    let mut raw = Reader::new(payload);
    let mut stage = 1_u16;
    let mut counts = [0_u64; 13];
    let mut domain_counts = [0_u64; 3];
    let mut domain_index = 0_usize;
    let mut prefix_end = None;
    let mut manifest = None;
    let mut excluded = 0_u64;
    let mut a = ControlArtifact {
        base: crate::Artifact {
            minor: 0,
            inputs: Vec::new(),
            sources: Vec::new(),
            bodies: Vec::new(),
            sites: Vec::new(),
            ledgers: Vec::new(),
            extensions: Vec::new(),
        },
        scopes: Vec::new(),
        blocks: Vec::new(),
        statements: Vec::new(),
        terminators: Vec::new(),
        edges: Vec::new(),
        span_frames: Vec::new(),
        control_ledgers: Vec::new(),
    };
    a.scopes
        .try_reserve_exact(preflight[8])
        .map_err(|_| limit())?;
    a.blocks
        .try_reserve_exact(preflight[9])
        .map_err(|_| limit())?;
    a.statements
        .try_reserve_exact(preflight[10])
        .map_err(|_| limit())?;
    a.terminators
        .try_reserve_exact(preflight[11])
        .map_err(|_| limit())?;
    a.edges
        .try_reserve_exact(preflight[12])
        .map_err(|_| limit())?;
    a.span_frames
        .try_reserve_exact(preflight[13])
        .map_err(|_| limit())?;
    a.control_ledgers
        .try_reserve_exact(preflight[14])
        .map_err(|_| limit())?;
    for i in 0..frame_count {
        let at = raw.at;
        let tag = raw.u16()?;
        let flags = raw.u16()?;
        let n = usize::try_from(raw.u32()?).map_err(|_| Error::Overflow)?;
        let data = raw.take(n)?;
        if flags != 1
            || !(1..=14).contains(&tag)
            || (tag == 6 && i + 1 != frame_count)
            || tag < stage && tag != 6
        {
            return Err(Error::UnsupportedSchema);
        }
        if (1..=5).contains(&tag) {
            if prefix_end.is_some() {
                return Err(Error::NonCanonical);
            }
            counts[usize::from(tag - 1)] = counts[usize::from(tag - 1)]
                .checked_add(1)
                .ok_or(Error::Overflow)?;
            if tag == 5 {
                if data.len() != 32 {
                    return Err(Error::UnsupportedSchema);
                }
                excluded = excluded
                    .checked_add(u64::from_le_bytes(
                        data[24..32].try_into().map_err(|_| Error::Truncated)?,
                    ))
                    .ok_or(Error::Overflow)?;
            }
        } else if tag == 7 {
            prefix_end.get_or_insert(at);
            if domain_index >= 3 || data.len() != 16 {
                return Err(Error::UnsupportedSchema);
            }
            let mut d = Reader::new(data);
            if d.u16()? != u16::try_from(domain_index + 1).map_err(|_| Error::Overflow)?
                || d.u16()? != 1
                || d.u16()? != 1
                || d.u16()? != 0
            {
                return Err(Error::UnsupportedSchema);
            }
            domain_counts[domain_index] = d.u64()?;
            d.finish()?;
            domain_index += 1;
            counts[5] += 1;
        } else if (8..=14).contains(&tag) {
            if prefix_end.is_none() || domain_index != 3 {
                return Err(Error::Incomplete);
            }
            parse_row(tag, data, &mut a, limits)?;
            counts[usize::from(tag - 2)] = counts[usize::from(tag - 2)]
                .checked_add(1)
                .ok_or(Error::Overflow)?;
        } else if tag == 6 {
            if prefix_end.is_none() || domain_index != 3 || data.len() != 176 {
                return Err(Error::Incomplete);
            }
            let mut c = Reader::new(data);
            if c.take(32)? != unit {
                return Err(Error::Integrity("unit identity"));
            }
            manifest = Some(c.take(32)?.try_into().map_err(|_| Error::Truncated)?);
            if c.u32()? != 0 || c.u16()? != 1 || c.u16()? != 0 {
                return Err(Error::Incomplete);
            }
            for actual in counts {
                if c.u64()? != actual {
                    return Err(Error::Incomplete);
                }
            }
            c.finish()?;
        } else {
            return Err(Error::UnsupportedSchema);
        }
        stage = if tag == 6 { 15 } else { tag };
    }
    raw.finish()?;
    if domain_index != 3
        || stage != 15
        || domain_counts
            != [
                counts[3],
                counts[7] + counts[8] + counts[9] + counts[10],
                counts[6] + counts[11],
            ]
    {
        return Err(Error::Incomplete);
    }
    let prefix = &payload[..prefix_end.ok_or(Error::Incomplete)?];
    let manifest = manifest.ok_or(Error::Incomplete)?;
    memory_guard(&a, frame_count, limits)?;
    let base_bytes = synthetic_v1(
        prefix,
        &unit,
        &manifest,
        &counts[..5].try_into().map_err(|_| Error::Overflow)?,
        excluded,
        limits,
    )?;
    a.base = crate::decode(&base_bytes, trusted, &limits.base)?;
    drop(base_bytes);
    // Parsed rows already carry canonical v1 BODY/SOURCE IDs. Re-encoding checks
    // every cross-domain join, numeric ordering and byte-level uniqueness.
    let canonical = encode(&a, trusted, limits)?;
    if canonical != bytes {
        return Err(Error::NonCanonical);
    }
    Ok(a)
}
