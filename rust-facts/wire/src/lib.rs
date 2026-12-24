//! Canonical, bounded LCPG-RustFacts v1 and v2 interchange.
//!
//! A successful decode proves internal byte integrity against supplied source bytes.
//! It does **not** authenticate the producer, compilation, host, or publication receipt.
//! No rustc-private type crosses this boundary. The [`control`] module adds a
//! required v2 Built-MIR control-fact capability without changing v1 bytes.
//! The [`uses`] module adds place-use rows (field paths and borrows) as
//! minor-1 extension frames, again without changing minor-0 bytes.

pub mod control;
pub mod events;
pub mod loans;
pub mod locks;
mod model;
pub mod receipt;
pub mod resolution;
pub mod uses;
pub use model::{
    Artifact, Body, Error, Extension, Input, Ledger, Limits, Site, Source, TrustedSource,
};

use core::cmp::Ordering;
use sha2::{Digest, Sha256};

const MAGIC: &[u8; 8] = b"LCPGRF1\0";
const SOURCE_DOMAIN: &[u8] = b"LCPGRF1/source-manifest\0";
const UNIT_DOMAIN: &[u8] = b"LCPGRF1/unit-identity\0";
const HEADER_BYTES: usize = 96;
const FRAME_HEADER_BYTES: usize = 8;

fn digest(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for part in parts {
        h.update(part);
    }
    h.finalize().into()
}

fn checked_len(a: usize, b: usize, limit: usize) -> Result<usize, Error> {
    let n = a.checked_add(b).ok_or(Error::Overflow)?;
    if n > limit {
        return Err(Error::Limit("artifact bytes"));
    }
    Ok(n)
}

fn append(out: &mut Vec<u8>, bytes: &[u8], limit: usize) -> Result<(), Error> {
    checked_len(out.len(), bytes.len(), limit)?;
    out.try_reserve(bytes.len())
        .map_err(|_| Error::Limit("allocation"))?;
    out.extend_from_slice(bytes);
    Ok(())
}

fn u16le(out: &mut Vec<u8>, n: u16, limit: usize) -> Result<(), Error> {
    append(out, &n.to_le_bytes(), limit)
}
fn u32le(out: &mut Vec<u8>, n: u32, limit: usize) -> Result<(), Error> {
    append(out, &n.to_le_bytes(), limit)
}
fn u64le(out: &mut Vec<u8>, n: u64, limit: usize) -> Result<(), Error> {
    append(out, &n.to_le_bytes(), limit)
}

fn frame(
    out: &mut Vec<u8>,
    tag: u16,
    flags: u16,
    payload: &[u8],
    limit: usize,
) -> Result<(), Error> {
    let n = u32::try_from(payload.len()).map_err(|_| Error::Limit("frame bytes"))?;
    checked_len(out.len(), FRAME_HEADER_BYTES, limit)?;
    checked_len(out.len() + FRAME_HEADER_BYTES, payload.len(), limit)?;
    u16le(out, tag, limit)?;
    u16le(out, flags, limit)?;
    u32le(out, n, limit)?;
    append(out, payload, limit)
}

/// Iterative in-place heapsort: native call depth is independent of row count.
fn heap_sort<T, F: Fn(&T, &T) -> Ordering>(items: &mut [T], less: F) {
    fn down<T, F: Fn(&T, &T) -> Ordering>(a: &mut [T], mut root: usize, end: usize, less: &F) {
        while let Some(left) = root.checked_mul(2).and_then(|x| x.checked_add(1)) {
            if left >= end {
                break;
            }
            let right = left + 1;
            let mut largest = left;
            if right < end && less(&a[left], &a[right]) == Ordering::Less {
                largest = right;
            }
            if less(&a[root], &a[largest]) != Ordering::Less {
                break;
            }
            a.swap(root, largest);
            root = largest;
        }
    }
    let n = items.len();
    for start in (0..n / 2).rev() {
        down(items, start, n, &less);
    }
    for end in (1..n).rev() {
        items.swap(0, end);
        down(items, 0, end, &less);
    }
}

fn order<T, F: Fn(&T, &T) -> Ordering>(rows: &[T], cmp: F) -> Result<Vec<usize>, Error> {
    let mut ids = Vec::new();
    ids.try_reserve_exact(rows.len())
        .map_err(|_| Error::Limit("allocation"))?;
    ids.extend(0..rows.len());
    heap_sort(&mut ids, |a, b| cmp(&rows[*a], &rows[*b]));
    Ok(ids)
}

fn map_id(map: &[(u32, u32)], old: u32) -> Result<u32, Error> {
    let i = map
        .binary_search_by_key(&old, |(x, _)| *x)
        .map_err(|_| Error::Malformed("dangling ID"))?;
    Ok(map[i].1)
}

fn make_id_map<T, F: Fn(&T) -> u32>(
    rows: &[T],
    sorted: &[usize],
    id: F,
) -> Result<Vec<(u32, u32)>, Error> {
    let mut map = Vec::new();
    map.try_reserve_exact(rows.len())
        .map_err(|_| Error::Limit("allocation"))?;
    for (new, &i) in sorted.iter().enumerate() {
        map.push((
            id(&rows[i]),
            u32::try_from(new).map_err(|_| Error::Overflow)?,
        ));
    }
    heap_sort(&mut map, |a, b| a.0.cmp(&b.0));
    if map.windows(2).any(|w| w[0].0 == w[1].0) {
        return Err(Error::Malformed("duplicate ID"));
    }
    Ok(map)
}

fn cap(n: usize, max: usize, what: &'static str) -> Result<(), Error> {
    if n > max {
        Err(Error::Limit(what))
    } else {
        Ok(())
    }
}

fn raw_string(value: &[u8], allow_empty: bool) -> Result<(), Error> {
    if (!allow_empty && value.is_empty()) || value.contains(&0) {
        return Err(Error::Malformed("invalid string"));
    }
    core::str::from_utf8(value).map_err(|_| Error::Malformed("non-UTF8 string"))?;
    Ok(())
}

fn validate_input(i: &Input, limits: &Limits) -> Result<(), Error> {
    cap(i.value.len(), limits.value_bytes, "input value")?;
    match i.kind {
        1 if i.value.as_slice() == [1] => {}
        2 if i.value.len() == 20 => {}
        3 | 6 | 8 | 13 => raw_string(&i.value, false)?,
        4 | 5 | 12 | 14 if i.value.len() == 32 => {}
        7 if i.value.as_slice() == 2024_u16.to_le_bytes() => {}
        9 if i.value.as_slice() == [1] => {}
        10 if !i.value.contains(&0) => {}
        11 => {
            if i.value.len() < 6 {
                return Err(Error::Malformed("environment entry"));
            }
            let name_len = usize::from(u16::from_le_bytes([i.value[0], i.value[1]]));
            let off = 2_usize.checked_add(name_len).ok_or(Error::Overflow)?;
            if name_len == 0 || off.checked_add(4).ok_or(Error::Overflow)? > i.value.len() {
                return Err(Error::Malformed("environment name"));
            }
            let name = &i.value[2..off];
            if !name.iter().all(|c| c.is_ascii() && *c != 0 && *c != b'=') {
                return Err(Error::Malformed("environment name"));
            }
            let value_len = u32::from_le_bytes(
                i.value[off..off + 4]
                    .try_into()
                    .map_err(|_| Error::Truncated)?,
            );
            let value_len = usize::try_from(value_len).map_err(|_| Error::Overflow)?;
            if off.checked_add(4).and_then(|v| v.checked_add(value_len)) != Some(i.value.len())
                || i.value[off + 4..].contains(&0)
            {
                return Err(Error::Malformed("environment value"));
            }
        }
        1..=14 => return Err(Error::UnsupportedSchema),
        _ => return Err(Error::UnsupportedSchema),
    }
    Ok(())
}

fn validate_inputs(
    rows: &[Input],
    sorted: &[usize],
    source_manifest: &[u8; 32],
    limits: &Limits,
) -> Result<(), Error> {
    cap(rows.len(), limits.inputs, "inputs")?;
    let mut seen = [false; 15];
    let mut argv = 0_u32;
    let mut env = 0_u32;
    let mut prev_env: Option<&[u8]> = None;
    for &j in sorted {
        let i = &rows[j];
        validate_input(i, limits)?;
        match i.kind {
            10 => {
                if i.ordinal != argv {
                    return Err(Error::Malformed("argv ordinal"));
                }
                argv = argv.checked_add(1).ok_or(Error::Overflow)?;
            }
            11 => {
                if i.ordinal != env {
                    return Err(Error::Malformed("environment ordinal"));
                }
                env = env.checked_add(1).ok_or(Error::Overflow)?;
                let name_len = usize::from(u16::from_le_bytes([i.value[0], i.value[1]]));
                let name = &i.value[2..2 + name_len];
                if prev_env.is_some_and(|p| p >= name) {
                    return Err(Error::Malformed("environment order/duplicate"));
                }
                prev_env = Some(name);
            }
            k => {
                if i.ordinal != 0 || seen[usize::from(k)] {
                    return Err(Error::Malformed("duplicate singleton"));
                }
                seen[usize::from(k)] = true;
                if k == 12 && i.value.as_slice() != source_manifest {
                    return Err(Error::Integrity("source manifest"));
                }
            }
        }
    }
    for (kind, found) in seen.iter().enumerate().take(15).skip(1) {
        if kind != 10 && kind != 11 && !found {
            return Err(Error::Malformed("missing singleton"));
        }
    }
    if argv == 0 {
        return Err(Error::Malformed("missing argv"));
    }
    Ok(())
}

fn site_cmp(a: &Site, b: &Site) -> Ordering {
    (
        a.body_id,
        a.basic_block,
        a.statement_index,
        a.operand_index,
        a.local_id,
        a.source_id,
        a.start_byte,
        a.end_byte,
        1_u8,
        a.relation,
        1_u8,
    )
        .cmp(&(
            b.body_id,
            b.basic_block,
            b.statement_index,
            b.operand_index,
            b.local_id,
            b.source_id,
            b.start_byte,
            b.end_byte,
            1_u8,
            b.relation,
            1_u8,
        ))
}

fn canonical_sites(
    a: &Artifact,
    body_map: &[(u32, u32)],
    source_map: &[(u32, u32)],
    limits: &Limits,
) -> Result<Vec<Site>, Error> {
    cap(a.sites.len(), limits.sites, "sites")?;
    let mut sites = Vec::new();
    sites
        .try_reserve_exact(a.sites.len())
        .map_err(|_| Error::Limit("allocation"))?;
    for site in &a.sites {
        if site.operand_index != 0
            || !matches!(site.relation, 1 | 2)
            || site.start_byte > site.end_byte
        {
            return Err(Error::Malformed("site domain/span"));
        }
        let mut s = site.clone();
        s.body_id = map_id(body_map, s.body_id)?;
        s.source_id = map_id(source_map, s.source_id)?;
        sites.push(s);
    }
    heap_sort(&mut sites, site_cmp);
    // Full sort alone cannot detect a repeated core key with conflicting anchors.
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| Error::Limit("allocation"))?;
    for s in &sites {
        keys.push((s.body_id, s.basic_block, s.statement_index, s.operand_index));
    }
    heap_sort(&mut keys, Ord::cmp);
    if keys.windows(2).any(|w| w[0] == w[1]) {
        return Err(Error::Malformed("duplicate site key"));
    }
    Ok(sites)
}

fn checked_total<'a, T: 'a>(
    items: impl IntoIterator<Item = &'a T>,
    mut f: impl FnMut(&'a T) -> u64,
) -> Result<u64, Error> {
    let mut total = 0_u64;
    for item in items {
        total = total.checked_add(f(item)).ok_or(Error::Overflow)?;
    }
    Ok(total)
}

fn source_frame(source: &Source, canonical_id: u32, limit: usize) -> Result<Vec<u8>, Error> {
    let mut payload = Vec::new();
    u32le(&mut payload, canonical_id, limit)?;
    append(&mut payload, &source.sha256, limit)?;
    u64le(&mut payload, source.byte_length, limit)?;
    append(&mut payload, &[1], limit)?;
    u32le(
        &mut payload,
        u32::try_from(source.path_label.len()).map_err(|_| Error::Overflow)?,
        limit,
    )?;
    append(&mut payload, source.path_label.as_bytes(), limit)?;
    let mut output = Vec::new();
    frame(&mut output, 2, 1, &payload, limit)?;
    Ok(output)
}

/// Derive the required INPUT-12 digest using the same SOURCE frame serializer
/// as `encode`. This one-source helper grants no compiler or producer authority.
pub fn source_manifest_for_one(
    source: &Source,
    trusted: &TrustedSource,
    limits: &Limits,
) -> Result<[u8; 32], Error> {
    cap(source.path_label.len(), limits.label_bytes, "source label")?;
    cap(
        trusted.bytes.len(),
        limits.total_source_bytes,
        "total source bytes",
    )?;
    raw_string(source.path_label.as_bytes(), false)?;
    if trusted.path_label != source.path_label
        || trusted.bytes.len()
            != usize::try_from(source.byte_length).map_err(|_| Error::Overflow)?
        || trusted.bytes.starts_with(&[0xef, 0xbb, 0xbf])
        || trusted.bytes.contains(&b'\r')
        || core::str::from_utf8(&trusted.bytes).is_err()
        || digest(&[&trusted.bytes]) != source.sha256
    {
        return Err(Error::SourceMismatch);
    }
    let bytes = source_frame(source, 0, limits.artifact_bytes)?;
    Ok(digest(&[SOURCE_DOMAIN, &bytes]))
}

/// Canonicalize caller row order and IDs, then serialize a complete v1 artifact.
/// `trusted_sources` is an out-of-band snapshot; labels are never opened as paths.
pub fn encode(
    a: &Artifact,
    trusted_sources: &[TrustedSource],
    limits: &Limits,
) -> Result<Vec<u8>, Error> {
    if a.sources.len() != 1 || trusted_sources.len() != 1 {
        return Err(Error::UnsupportedSchema);
    }
    // Preflight *actual* caller-owned sizes before comparisons, scans, hashes, or
    // allocation. A forged declaration must not make a huge trusted blob cheap.
    cap(a.inputs.len(), limits.inputs, "inputs")?;
    cap(a.sources.len(), limits.sources, "sources")?;
    cap(a.bodies.len(), limits.bodies, "bodies")?;
    cap(a.sites.len(), limits.sites, "sites")?;
    cap(a.ledgers.len(), limits.bodies, "ledgers")?;
    cap(a.extensions.len(), limits.extensions, "extensions")?;
    for input in &a.inputs {
        validate_input(input, limits)?;
    }
    for source in &a.sources {
        cap(source.path_label.len(), limits.label_bytes, "source label")?;
        let declared = usize::try_from(source.byte_length).map_err(|_| Error::Overflow)?;
        cap(declared, limits.total_source_bytes, "total source bytes")?;
    }
    let trusted = &trusted_sources[0];
    cap(trusted.path_label.len(), limits.label_bytes, "source label")?;
    cap(
        trusted.bytes.len(),
        limits.total_source_bytes,
        "total source bytes",
    )?;
    if trusted.bytes.len()
        != usize::try_from(a.sources[0].byte_length).map_err(|_| Error::Overflow)?
    {
        return Err(Error::SourceMismatch);
    }
    for body in &a.bodies {
        cap(body.diagnostic_name.len(), limits.label_bytes, "body label")?;
    }
    for extension in &a.extensions {
        cap(extension.payload.len(), limits.extension_bytes, "extension")?;
    }
    if a.minor == 0 && !a.extensions.is_empty() {
        return Err(Error::UnsupportedSchema);
    }
    let frame_count = a
        .inputs
        .len()
        .checked_add(a.sources.len())
        .and_then(|n| n.checked_add(a.bodies.len()))
        .and_then(|n| n.checked_add(a.sites.len()))
        .and_then(|n| n.checked_add(a.ledgers.len()))
        .and_then(|n| n.checked_add(a.extensions.len()))
        .and_then(|n| n.checked_add(1))
        .ok_or(Error::Overflow)?;
    cap(frame_count, limits.frames, "frames")?;

    let src_order = order(&a.sources, |x, y| {
        (x.sha256, x.byte_length, x.path_label.as_bytes()).cmp(&(
            y.sha256,
            y.byte_length,
            y.path_label.as_bytes(),
        ))
    })?;
    let src_map = make_id_map(&a.sources, &src_order, |s| s.id)?;
    let mut source_frames = Vec::new();
    let mut source_total = 0_usize;
    for (canonical_id, &idx) in src_order.iter().enumerate() {
        let s = &a.sources[idx];
        cap(s.path_label.len(), limits.label_bytes, "source label")?;
        raw_string(s.path_label.as_bytes(), false)?;
        let source_len = usize::try_from(s.byte_length).map_err(|_| Error::Overflow)?;
        source_total = source_total
            .checked_add(source_len)
            .ok_or(Error::Overflow)?;
        cap(
            source_total,
            limits.total_source_bytes,
            "total source bytes",
        )?;
        let mut matches = 0_u8;
        for trusted in trusted_sources {
            if trusted.bytes.starts_with(&[0xef, 0xbb, 0xbf])
                || trusted.bytes.contains(&b'\r')
                || core::str::from_utf8(&trusted.bytes).is_err()
            {
                return Err(Error::UnsupportedSchema);
            }
            if trusted.path_label == s.path_label
                && trusted.bytes.len() == source_len
                && digest(&[&trusted.bytes]) == s.sha256
            {
                matches = matches.saturating_add(1);
            }
        }
        if matches != 1 {
            return Err(Error::SourceMismatch);
        }
        if canonical_id > 0
            && a.sources[src_order[canonical_id - 1]].sha256 == s.sha256
            && a.sources[src_order[canonical_id - 1]].byte_length == s.byte_length
            && a.sources[src_order[canonical_id - 1]].path_label == s.path_label
        {
            return Err(Error::Malformed("duplicate source"));
        }
        append(
            &mut source_frames,
            &source_frame(
                s,
                u32::try_from(canonical_id).map_err(|_| Error::Overflow)?,
                limits.artifact_bytes,
            )?,
            limits.artifact_bytes,
        )?;
    }
    let source_manifest = digest(&[SOURCE_DOMAIN, &source_frames]);

    let input_order = order(&a.inputs, |x, y| {
        (x.kind, x.ordinal, x.value.as_slice()).cmp(&(y.kind, y.ordinal, y.value.as_slice()))
    })?;
    validate_inputs(&a.inputs, &input_order, &source_manifest, limits)?;
    let mut input_frames = Vec::new();
    for &idx in &input_order {
        let i = &a.inputs[idx];
        let mut p = Vec::new();
        u16le(&mut p, i.kind, limits.artifact_bytes)?;
        u32le(&mut p, i.ordinal, limits.artifact_bytes)?;
        u32le(
            &mut p,
            u32::try_from(i.value.len()).map_err(|_| Error::Overflow)?,
            limits.artifact_bytes,
        )?;
        append(&mut p, &i.value, limits.artifact_bytes)?;
        frame(&mut input_frames, 1, 1, &p, limits.artifact_bytes)?;
    }
    let unit_identity = digest(&[UNIT_DOMAIN, &input_frames, &source_frames]);

    let body_order = order(&a.bodies, |x, y| {
        (x.opaque_def_path_hash, x.diagnostic_name.as_bytes())
            .cmp(&(y.opaque_def_path_hash, y.diagnostic_name.as_bytes()))
    })?;
    let body_map = make_id_map(&a.bodies, &body_order, |b| b.id)?;
    let sites = canonical_sites(a, &body_map, &src_map, limits)?;
    let mut payload = Vec::new();
    append(&mut payload, &input_frames, limits.artifact_bytes)?;
    append(&mut payload, &source_frames, limits.artifact_bytes)?;
    for (canonical_id, &idx) in body_order.iter().enumerate() {
        let b = &a.bodies[idx];
        cap(b.diagnostic_name.len(), limits.label_bytes, "body label")?;
        raw_string(b.diagnostic_name.as_bytes(), false)?;
        if canonical_id > 0
            && a.bodies[body_order[canonical_id - 1]].opaque_def_path_hash == b.opaque_def_path_hash
        {
            return Err(Error::Malformed("duplicate body key"));
        }
        let mut p = Vec::new();
        u32le(
            &mut p,
            u32::try_from(canonical_id).map_err(|_| Error::Overflow)?,
            limits.artifact_bytes,
        )?;
        append(&mut p, &b.opaque_def_path_hash, limits.artifact_bytes)?;
        append(&mut p, &[1], limits.artifact_bytes)?;
        u32le(
            &mut p,
            u32::try_from(b.diagnostic_name.len()).map_err(|_| Error::Overflow)?,
            limits.artifact_bytes,
        )?;
        append(&mut p, b.diagnostic_name.as_bytes(), limits.artifact_bytes)?;
        frame(&mut payload, 3, 1, &p, limits.artifact_bytes)?;
    }
    for s in &sites {
        let source =
            &a.sources[src_order[usize::try_from(s.source_id).map_err(|_| Error::Overflow)?]];
        if s.end_byte > source.byte_length {
            return Err(Error::Malformed("site out of source"));
        }
        let mut p = Vec::new();
        for n in [
            s.body_id,
            s.basic_block,
            s.statement_index,
            s.operand_index,
            s.local_id,
            s.source_id,
        ] {
            u32le(&mut p, n, limits.artifact_bytes)?;
        }
        u64le(&mut p, s.start_byte, limits.artifact_bytes)?;
        u64le(&mut p, s.end_byte, limits.artifact_bytes)?;
        append(&mut p, &[1, s.relation, 1, 0], limits.artifact_bytes)?;
        frame(&mut payload, 4, 1, &p, limits.artifact_bytes)?;
    }
    let mut ledgers = Vec::new();
    ledgers
        .try_reserve_exact(a.ledgers.len())
        .map_err(|_| Error::Limit("allocation"))?;
    for l in &a.ledgers {
        let mut mapped = l.clone();
        mapped.body_id = map_id(&body_map, l.body_id)?;
        ledgers.push(mapped);
    }
    heap_sort(&mut ledgers, |x, y| x.body_id.cmp(&y.body_id));
    if ledgers.len() != a.bodies.len() {
        return Err(Error::Incomplete);
    }
    let mut pos = 0_usize;
    for (id, l) in ledgers.iter().enumerate() {
        if l.body_id != u32::try_from(id).map_err(|_| Error::Overflow)? {
            return Err(Error::Incomplete);
        }
        let mut matching = 0_u64;
        while pos < sites.len() && sites[pos].body_id == l.body_id {
            matching = matching.checked_add(1).ok_or(Error::Overflow)?;
            pos += 1;
        }
        if l.visited_eligible != matching || l.emitted_rows != matching {
            return Err(Error::Incomplete);
        }
        let mut p = Vec::new();
        u32le(&mut p, l.body_id, limits.artifact_bytes)?;
        u16le(&mut p, 1, limits.artifact_bytes)?;
        u16le(&mut p, 1, limits.artifact_bytes)?;
        u64le(&mut p, l.visited_eligible, limits.artifact_bytes)?;
        u64le(&mut p, l.emitted_rows, limits.artifact_bytes)?;
        u64le(&mut p, l.excluded_scanned_use_sites, limits.artifact_bytes)?;
        frame(&mut payload, 5, 1, &p, limits.artifact_bytes)?;
    }
    if pos != sites.len() {
        return Err(Error::Incomplete);
    }
    let extension_order = order(&a.extensions, |x, y| {
        (x.tag, x.payload.as_slice()).cmp(&(y.tag, y.payload.as_slice()))
    })?;
    for (n, &idx) in extension_order.iter().enumerate() {
        let e = &a.extensions[idx];
        if e.tag < 0x8000 {
            return Err(Error::UnsupportedSchema);
        }
        cap(e.payload.len(), limits.extension_bytes, "extension")?;
        if n > 0 && a.extensions[extension_order[n - 1]] == *e {
            return Err(Error::Malformed("duplicate extension"));
        }
        frame(&mut payload, e.tag, 0, &e.payload, limits.artifact_bytes)?;
    }
    let excluded_total = checked_total(&ledgers, |l| l.excluded_scanned_use_sites)?;
    let mut commit = Vec::new();
    append(&mut commit, &unit_identity, limits.artifact_bytes)?;
    append(&mut commit, &source_manifest, limits.artifact_bytes)?;
    u32le(&mut commit, 0, limits.artifact_bytes)?;
    u16le(&mut commit, 1, limits.artifact_bytes)?;
    u16le(&mut commit, 1, limits.artifact_bytes)?;
    for n in [
        a.inputs.len(),
        a.sources.len(),
        a.bodies.len(),
        sites.len(),
        ledgers.len(),
    ] {
        u64le(
            &mut commit,
            u64::try_from(n).map_err(|_| Error::Overflow)?,
            limits.artifact_bytes,
        )?;
    }
    u64le(
        &mut commit,
        u64::try_from(sites.len()).map_err(|_| Error::Overflow)?,
        limits.artifact_bytes,
    )?;
    u64le(&mut commit, excluded_total, limits.artifact_bytes)?;
    if commit.len() != 128 {
        return Err(Error::Malformed("commit layout"));
    }
    frame(&mut payload, 6, 1, &commit, limits.artifact_bytes)?;

    let total = checked_len(HEADER_BYTES, payload.len(), limits.artifact_bytes)?;
    let mut out = Vec::new();
    out.try_reserve_exact(total)
        .map_err(|_| Error::Limit("allocation"))?;
    append(&mut out, MAGIC, limits.artifact_bytes)?;
    u16le(&mut out, 1, limits.artifact_bytes)?;
    u16le(&mut out, a.minor, limits.artifact_bytes)?;
    u32le(&mut out, 96, limits.artifact_bytes)?;
    u64le(
        &mut out,
        u64::try_from(payload.len()).map_err(|_| Error::Overflow)?,
        limits.artifact_bytes,
    )?;
    u32le(
        &mut out,
        u32::try_from(frame_count).map_err(|_| Error::Overflow)?,
        limits.artifact_bytes,
    )?;
    u32le(&mut out, 0, limits.artifact_bytes)?;
    append(&mut out, &digest(&[&payload]), limits.artifact_bytes)?;
    append(&mut out, &unit_identity, limits.artifact_bytes)?;
    if out.len() != HEADER_BYTES {
        return Err(Error::Malformed("envelope layout"));
    }
    append(&mut out, &payload, limits.artifact_bytes)?;
    Ok(out)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.at.checked_add(n).ok_or(Error::Overflow)?;
        let bytes = self.bytes.get(self.at..end).ok_or(Error::Truncated)?;
        self.at = end;
        Ok(bytes)
    }
    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_le_bytes(
            self.take(2)?.try_into().map_err(|_| Error::Truncated)?,
        ))
    }
    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().map_err(|_| Error::Truncated)?,
        ))
    }
    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().map_err(|_| Error::Truncated)?,
        ))
    }
    fn finish(&self) -> Result<(), Error> {
        if self.at == self.bytes.len() {
            Ok(())
        } else {
            Err(Error::NonCanonical)
        }
    }
}

fn owned(bytes: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    cap(bytes.len(), limit, "owned bytes")?;
    let mut v = Vec::new();
    v.try_reserve_exact(bytes.len())
        .map_err(|_| Error::Limit("allocation"))?;
    v.extend_from_slice(bytes);
    Ok(v)
}

fn label(bytes: &[u8], limit: usize) -> Result<String, Error> {
    cap(bytes.len(), limit, "label")?;
    raw_string(bytes, false)?;
    let mut s = String::new();
    s.try_reserve(bytes.len())
        .map_err(|_| Error::Limit("allocation"))?;
    s.push_str(core::str::from_utf8(bytes).map_err(|_| Error::Malformed("label UTF8"))?);
    Ok(s)
}

/// Parse and validate the bounded frame structure before canonical re-encoding.
/// Keep this frame separate from `encode`: both functions have substantial fixed
/// stack use, and nested execution would violate the small-stack decoder contract.
#[inline(never)]
fn parse_frame_artifact(bytes: &[u8], limits: &Limits) -> Result<(Artifact, [u8; 32]), Error> {
    cap(bytes.len(), limits.artifact_bytes, "artifact bytes")?;
    if bytes.len() < HEADER_BYTES {
        return Err(Error::Truncated);
    }
    let mut head = Reader::new(&bytes[..HEADER_BYTES]);
    if head.take(8)? != MAGIC {
        return Err(Error::UnsupportedSchema);
    }
    if head.u16()? != 1 {
        return Err(Error::UnsupportedSchema);
    }
    let minor = head.u16()?;
    if head.u32()? != 96 {
        return Err(Error::UnsupportedSchema);
    }
    let payload_len = usize::try_from(head.u64()?).map_err(|_| Error::Overflow)?;
    let frame_count = usize::try_from(head.u32()?).map_err(|_| Error::Overflow)?;
    cap(frame_count, limits.frames, "frames")?;
    if head.u32()? != 0 {
        return Err(Error::UnsupportedSchema);
    }
    let payload_digest = head.take(32)?;
    let unit_digest = head.take(32)?;
    head.finish()?;
    if HEADER_BYTES.checked_add(payload_len) != Some(bytes.len()) {
        return Err(Error::Truncated);
    }
    let payload = &bytes[HEADER_BYTES..];
    if digest(&[payload]) != payload_digest {
        return Err(Error::Integrity("payload"));
    }

    // Preflight all frame offsets before allocating row tables.
    let mut scan = Reader::new(payload);
    for _ in 0..frame_count {
        let _tag = scan.u16()?;
        let _flags = scan.u16()?;
        let n = usize::try_from(scan.u32()?).map_err(|_| Error::Overflow)?;
        scan.take(n)?;
    }
    scan.finish()?;
    let mut input_count = 0;
    let mut source_count = 0;
    let mut body_count = 0;
    let mut site_count = 0;
    let mut ledger_count = 0;
    let mut extension_count = 0;
    let mut p = Reader::new(payload);
    let mut a = Artifact {
        minor,
        inputs: Vec::new(),
        sources: Vec::new(),
        bodies: Vec::new(),
        sites: Vec::new(),
        ledgers: Vec::new(),
        extensions: Vec::new(),
    };
    let mut stage = 1_u8;
    let mut commit_data = None;
    for index in 0..frame_count {
        let tag = p.u16()?;
        let flags = p.u16()?;
        let n = usize::try_from(p.u32()?).map_err(|_| Error::Overflow)?;
        let data = p.take(n)?;
        let next_stage = match tag {
            1..=5 => u8::try_from(tag).map_err(|_| Error::Overflow)?,
            6 => 7,
            0x8000..=0xffff => 6,
            _ => return Err(Error::UnsupportedSchema),
        };
        if next_stage < stage || (stage == 7) {
            return Err(Error::NonCanonical);
        }
        if tag == 6 && index + 1 != frame_count {
            return Err(Error::NonCanonical);
        }
        if tag <= 6 && flags != 1 || tag >= 0x8000 && flags != 0 {
            return Err(Error::UnsupportedSchema);
        }
        stage = next_stage;
        let mut r = Reader::new(data);
        match tag {
            1 => {
                input_count += 1;
                cap(input_count, limits.inputs, "inputs")?;
                let kind = r.u16()?;
                let ordinal = r.u32()?;
                let len = usize::try_from(r.u32()?).map_err(|_| Error::Overflow)?;
                cap(len, limits.value_bytes, "input value")?;
                let value = owned(r.take(len)?, limits.value_bytes)?;
                a.inputs
                    .try_reserve(1)
                    .map_err(|_| Error::Limit("allocation"))?;
                a.inputs.push(Input {
                    kind,
                    ordinal,
                    value,
                });
            }
            2 => {
                source_count += 1;
                cap(source_count, limits.sources, "sources")?;
                let id = r.u32()?;
                let sha256: [u8; 32] = r.take(32)?.try_into().map_err(|_| Error::Truncated)?;
                let byte_length = r.u64()?;
                if r.u8()? != 1 {
                    return Err(Error::UnsupportedSchema);
                }
                let len = usize::try_from(r.u32()?).map_err(|_| Error::Overflow)?;
                let path_label = label(r.take(len)?, limits.label_bytes)?;
                a.sources
                    .try_reserve(1)
                    .map_err(|_| Error::Limit("allocation"))?;
                a.sources.push(Source {
                    id,
                    sha256,
                    byte_length,
                    path_label,
                });
            }
            3 => {
                body_count += 1;
                cap(body_count, limits.bodies, "bodies")?;
                let id = r.u32()?;
                let opaque_def_path_hash = r.take(16)?.try_into().map_err(|_| Error::Truncated)?;
                if r.u8()? != 1 {
                    return Err(Error::UnsupportedSchema);
                }
                let len = usize::try_from(r.u32()?).map_err(|_| Error::Overflow)?;
                let diagnostic_name = label(r.take(len)?, limits.label_bytes)?;
                a.bodies
                    .try_reserve(1)
                    .map_err(|_| Error::Limit("allocation"))?;
                a.bodies.push(Body {
                    id,
                    opaque_def_path_hash,
                    diagnostic_name,
                });
            }
            4 => {
                site_count += 1;
                cap(site_count, limits.sites, "sites")?;
                if data.len() != 44 {
                    return Err(Error::UnsupportedSchema);
                }
                let body_id = r.u32()?;
                let basic_block = r.u32()?;
                let statement_index = r.u32()?;
                let operand_index = r.u32()?;
                let local_id = r.u32()?;
                let source_id = r.u32()?;
                let start_byte = r.u64()?;
                let end_byte = r.u64()?;
                if r.u8()? != 1 {
                    return Err(Error::UnsupportedSchema);
                }
                let relation = r.u8()?;
                if r.u8()? != 1 || r.u8()? != 0 {
                    return Err(Error::UnsupportedSchema);
                }
                a.sites
                    .try_reserve(1)
                    .map_err(|_| Error::Limit("allocation"))?;
                a.sites.push(Site {
                    body_id,
                    basic_block,
                    statement_index,
                    operand_index,
                    local_id,
                    source_id,
                    start_byte,
                    end_byte,
                    relation,
                });
            }
            5 => {
                ledger_count += 1;
                cap(ledger_count, limits.bodies, "ledgers")?;
                if data.len() != 32 {
                    return Err(Error::UnsupportedSchema);
                }
                let body_id = r.u32()?;
                if r.u16()? != 1 || r.u16()? != 1 {
                    return Err(Error::Incomplete);
                }
                let visited_eligible = r.u64()?;
                let emitted_rows = r.u64()?;
                let excluded_scanned_use_sites = r.u64()?;
                a.ledgers
                    .try_reserve(1)
                    .map_err(|_| Error::Limit("allocation"))?;
                a.ledgers.push(Ledger {
                    body_id,
                    visited_eligible,
                    emitted_rows,
                    excluded_scanned_use_sites,
                });
            }
            6 => {
                if data.len() != 128 {
                    return Err(Error::UnsupportedSchema);
                }
                r.take(n)?;
                commit_data = Some(data);
            }
            _ => {
                extension_count += 1;
                cap(extension_count, limits.extensions, "extensions")?;
                cap(data.len(), limits.extension_bytes, "extension")?;
                a.extensions
                    .try_reserve(1)
                    .map_err(|_| Error::Limit("allocation"))?;
                a.extensions.push(Extension {
                    tag,
                    payload: owned(data, limits.extension_bytes)?,
                });
                r.take(n)?;
            }
        }
        r.finish()?;
    }
    p.finish()?;
    if a.sources.len() != 1 || (minor == 0 && !a.extensions.is_empty()) {
        return Err(Error::UnsupportedSchema);
    }
    let Some(commit) = commit_data else {
        return Err(Error::Incomplete);
    };
    let mut c = Reader::new(commit);
    if c.take(32)? != unit_digest {
        return Err(Error::Integrity("unit identity"));
    }
    let manifest: [u8; 32] = c.take(32)?.try_into().map_err(|_| Error::Truncated)?;
    if c.u32()? != 0 || c.u16()? != 1 || c.u16()? != 1 {
        return Err(Error::Incomplete);
    }
    for expected in [
        a.inputs.len(),
        a.sources.len(),
        a.bodies.len(),
        a.sites.len(),
        a.ledgers.len(),
    ] {
        if c.u64()? != u64::try_from(expected).map_err(|_| Error::Overflow)? {
            return Err(Error::Incomplete);
        }
    }
    if c.u64()? != u64::try_from(a.sites.len()).map_err(|_| Error::Overflow)? {
        return Err(Error::Incomplete);
    }
    if c.u64()? != checked_total(&a.ledgers, |l| l.excluded_scanned_use_sites)? {
        return Err(Error::Incomplete);
    }
    c.finish()?;
    Ok((a, manifest))
}

/// Decode only a complete canonical artifact, with an explicit trusted source snapshot.
/// The result remains *unauthenticated* until a separate producer receipt is checked.
pub fn decode(
    bytes: &[u8],
    trusted_sources: &[TrustedSource],
    limits: &Limits,
) -> Result<Artifact, Error> {
    let (a, manifest) = parse_frame_artifact(bytes, limits)?;
    let canonical = encode(&a, trusted_sources, limits)?;
    if canonical != bytes {
        return Err(Error::NonCanonical);
    }
    // Explicitly check the parsed manifest, though canonical equality already binds it.
    if a.inputs
        .iter()
        .find(|i| i.kind == 12)
        .is_none_or(|i| i.value.as_slice() != manifest.as_slice())
    {
        return Err(Error::Integrity("source manifest"));
    }
    Ok(a)
}
