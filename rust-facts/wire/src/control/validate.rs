use super::*;
use crate::{Error, Site, cap, heap_sort, make_id_map, map_id, order, raw_string};

pub(super) struct Canonical {
    pub scopes: Vec<Scope>,
    pub blocks: Vec<Block>,
    pub statements: Vec<Statement>,
    pub terminators: Vec<Terminator>,
    pub edges: Vec<Edge>,
    pub spans: Vec<SpanFrame>,
    pub ledgers: Vec<ControlLedger>,
}

fn rows<T: Clone, F: Fn(&T, &T) -> core::cmp::Ordering>(
    input: &[T],
    compare: F,
) -> Result<Vec<T>, Error> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(input.len())
        .map_err(|_| Error::Limit("allocation"))?;
    result.extend_from_slice(input);
    heap_sort(&mut result, compare);
    Ok(result)
}

fn body_count<T, F: Fn(&T) -> u32>(rows: &[T], body: u32, get: F) -> usize {
    let start = rows.partition_point(|r| get(r) < body);
    let end = rows.partition_point(|r| get(r) <= body);
    end - start
}

fn present_id(id: u32) -> Result<u32, Error> {
    if id == u32::MAX {
        Err(Error::Malformed("absent required ID"))
    } else {
        Ok(id)
    }
}

fn validate_term(t: &Terminator) -> Result<(), Error> {
    if !(1..=15).contains(&t.kind) || t.term_flags & !0x1f != 0 {
        return Err(Error::UnsupportedSchema);
    }
    let zero_hash = [0; 16];
    let call = t.kind == 8 || t.kind == 9;
    if call != (t.call_class != 0)
        || t.call_class > 3
        || (t.call_class != 1 && t.declared_fn_def_hash != zero_hash)
    {
        return Err(Error::Malformed("call classification"));
    }
    if (t.kind == 10 && t.assert_expected > 1) || (t.kind != 10 && t.assert_expected != 2) {
        return Err(Error::Malformed("assert expected"));
    }
    if t.kind == 2 {
        match (t.switch_type, t.switch_bits) {
            (1, 1) | (2, 32) => {}
            (3 | 4, 8 | 16 | 32 | 64 | 128) => {}
            _ => return Err(Error::Malformed("switch type/width")),
        }
    } else if t.switch_type != 0 || t.switch_bits != 0 {
        return Err(Error::Malformed("non-switch discriminant"));
    }
    if t.kind == 7 {
        if t.term_flags & !0x10 != 0 {
            return Err(Error::Malformed("drop flags"));
        }
    } else if t.kind == 15 {
        if t.term_flags & !0x0f != 0 {
            return Err(Error::Malformed("asm flags"));
        }
        let naked = t.term_flags & 2 != 0;
        let noreturn = t.term_flags & 4 != 0;
        let may_unwind = t.term_flags & 8 != 0;
        let has_fallthrough = t.term_flags & 1 != 0;
        if has_fallthrough == (naked || noreturn) {
            return Err(Error::Malformed("asm fallthrough"));
        }
        if !may_unwind && t.unwind_action != 2 {
            return Err(Error::Malformed("asm unwind flag/action"));
        }
    } else if t.term_flags != 0 {
        return Err(Error::Malformed("unexpected terminator flags"));
    }
    match t.kind {
        4 if t.unwind_action == 3 || t.unwind_action == 4 => {}
        7 | 8 | 10 | 14 | 15 if (1..=5).contains(&t.unwind_action) => {}
        4 | 7 | 8 | 10 | 14 | 15 => return Err(Error::Malformed("unwind action")),
        _ if t.unwind_action == 0 => {}
        _ => return Err(Error::Malformed("unexpected unwind action")),
    }
    Ok(())
}

fn switch_case(t: &Terminator, e: &Edge) -> Result<u128, Error> {
    let value = u128::from_le_bytes(e.switch_value);
    let width = u32::from(t.switch_bits);
    if width < 128 && value >> width != 0 {
        return Err(Error::Malformed("switch high bits"));
    }
    match t.switch_type {
        1 if value > 1 => return Err(Error::Malformed("bool switch value")),
        2 if value > 0x10ffff || (0xd800..=0xdfff).contains(&value) => {
            return Err(Error::Malformed("char switch value"));
        }
        _ => {}
    }
    Ok(value)
}

fn check_edges(t: &Terminator, edges: &[Edge]) -> Result<(), Error> {
    let cleanup = t.unwind_action == 5;
    let target_count = edges
        .iter()
        .filter(|e| !matches!(e.role, 5 | 8 | 10 | 15 | 17))
        .count();
    if target_count != usize::try_from(t.observed_target_count).map_err(|_| Error::Overflow)? {
        return Err(Error::Incomplete);
    }
    match t.kind {
        1 | 10 | 14 if t.observed_target_count != 1 => return Err(Error::Incomplete),
        2 if t.observed_target_count == 0 => return Err(Error::Incomplete),
        7 | 11 if !(1..=2).contains(&t.observed_target_count) => return Err(Error::Incomplete),
        8 if t.observed_target_count > 1 => return Err(Error::Incomplete),
        13 if t.observed_target_count != 2 => return Err(Error::Incomplete),
        3 | 4 | 5 | 6 | 9 | 12 if t.observed_target_count != 0 => return Err(Error::Incomplete),
        _ => {}
    }
    let mut last_switch = None;
    let mut state = 0_u8;
    for (i, e) in edges.iter().enumerate() {
        if e.ordinal != u32::try_from(i).map_err(|_| Error::Overflow)? {
            return Err(Error::NonCanonical);
        }
        let role = e.role;
        let nonoperational = matches!(role, 14 | 15);
        if e.operational == nonoperational {
            return Err(Error::Malformed("edge operational bit"));
        }
        if role == 2 {
            let case = switch_case(t, e)?;
            if last_switch.is_some_and(|v| case <= v) {
                return Err(Error::NonCanonical);
            }
            last_switch = Some(case);
        } else if e.switch_value != [0; 16] {
            return Err(Error::Malformed("non-case switch bytes"));
        }
        state = match (t.kind, state, role) {
            (1, 0, 1) => 1,
            (2, 0, 2) | (2, 1, 2) => 1,
            (2, 0 | 1, 3) => 2,
            (7, 0, 4) => 1,
            (7, 1, 5) if cleanup => 2,
            (7, 1 | 2, 6) => 3,
            (8, 0, 7) => 1,
            (8, 0 | 1, 8) if cleanup => 2,
            (10, 0, 9) => 1,
            (10, 1, 10) if cleanup => 2,
            (11, 0, 11) => 1,
            (11, 1, 12) => 2,
            (13, 0, 13) => 1,
            (13, 1, 14) => 2,
            (14, 0, 13) => 1,
            (14, 1, 15) if cleanup => 2,
            (15, 0, 18) if t.term_flags & 1 != 0 => 1,
            (15, 0, 16) if t.term_flags & 1 == 0 => 1,
            (15, 1, 16) => 1,
            (15, 0, 17) if cleanup && t.term_flags & 1 == 0 => 2,
            (15, 1, 17) if cleanup => 2,
            _ => return Err(Error::Malformed("edge role/order")),
        };
    }
    let complete = match t.kind {
        1 => state == 1,
        2 => state == 2,
        7 => {
            state
                == if cleanup {
                    2 + u8::from(state == 3)
                } else {
                    1 + 2 * u8::from(state == 3)
                }
        }
        8 => !cleanup || state == 2,
        10 => state == if cleanup { 2 } else { 1 },
        11 => state == 1 || state == 2,
        13 => state == 2,
        14 => state == if cleanup { 2 } else { 1 },
        15 => {
            let fallthrough = t.term_flags & 1 != 0;
            (!fallthrough || !edges.is_empty())
                && (!cleanup || state == 2)
                && (cleanup || state != 2)
        }
        _ => edges.is_empty(),
    };
    if !complete {
        return Err(Error::Incomplete);
    }
    Ok(())
}

fn validate_spans(
    c: &Canonical,
    body_count: usize,
    source_len: u64,
    limits: &ControlLimits,
) -> Result<(), Error> {
    let mut label_total = 0_usize;
    let mut prior_owner = None;
    let mut last_root = false;
    for (i, s) in c.spans.iter().enumerate() {
        if usize::from(s.depth) >= limits.span_depth || !(1..=4).contains(&s.owner_kind) {
            return Err(Error::Limit("span depth/owner"));
        }
        cap(s.label.len(), limits.span_label_bytes, "span label")?;
        raw_string(s.label.as_bytes(), true)?;
        if (s.expansion_kind == 0 || s.expansion_kind > 3) && !s.label.is_empty() {
            return Err(Error::Malformed("non-macro span label"));
        }
        label_total = label_total
            .checked_add(s.label.len())
            .ok_or(Error::Overflow)?;
        cap(label_total, limits.total_span_label_bytes, "span labels")?;
        if usize::try_from(s.body).map_err(|_| Error::Overflow)? >= body_count {
            return Err(Error::Malformed("span body"));
        }
        let owner = (s.body, s.owner_kind, s.primary, s.secondary);
        if prior_owner == Some(owner) {
            if last_root || s.depth != c.spans[i - 1].depth.checked_add(1).ok_or(Error::Overflow)? {
                return Err(Error::Malformed("span chain depth"));
            }
        } else {
            if prior_owner.is_some() && !last_root {
                return Err(Error::Incomplete);
            }
            if s.depth != 0 {
                return Err(Error::Malformed("span first depth"));
            }
        }
        let root = matches!(s.span_state, 1..=3);
        if root {
            if s.expansion_kind != 0 {
                return Err(Error::Malformed("root expansion kind"));
            }
        } else if !matches!(s.span_state, 4 | 5) || s.expansion_kind == 0 || s.expansion_kind > 20 {
            return Err(Error::Malformed("generated expansion kind"));
        }
        if s.span_state == 1 {
            if s.source_id != Some(0) || s.start > s.end || s.end > source_len {
                return Err(Error::Malformed("exact span source"));
            }
        } else if s.source_id.is_some() || s.start != 0 || s.end != 0 {
            return Err(Error::Malformed("unavailable span coordinates"));
        }
        if (s.owner_kind == 1 || s.owner_kind == 2 || s.owner_kind == 4) && s.secondary != 0 {
            return Err(Error::Malformed("span owner key"));
        }
        prior_owner = Some(owner);
        last_root = root;
    }
    if prior_owner.is_some() && !last_root {
        return Err(Error::Incomplete);
    }
    Ok(())
}

pub(super) fn canonicalize(
    a: &ControlArtifact,
    limits: &ControlLimits,
) -> Result<Canonical, Error> {
    cap(a.scopes.len(), limits.scopes, "scopes")?;
    cap(a.blocks.len(), limits.blocks, "blocks")?;
    cap(a.statements.len(), limits.statements, "statements")?;
    cap(a.terminators.len(), limits.terminators, "terminators")?;
    cap(a.edges.len(), limits.edges, "edges")?;
    cap(a.span_frames.len(), limits.span_frames, "span frames")?;
    cap(
        a.control_ledgers.len(),
        limits.base.bodies,
        "control ledgers",
    )?;
    if a.base.sources.len() != 1 {
        return Err(Error::UnsupportedSchema);
    }
    let body_order = order(&a.base.bodies, |x, y| {
        (x.opaque_def_path_hash, x.diagnostic_name.as_bytes())
            .cmp(&(y.opaque_def_path_hash, y.diagnostic_name.as_bytes()))
    })?;
    let body_map = make_id_map(&a.base.bodies, &body_order, |b| b.id)?;
    let source_id = a.base.sources[0].id;
    let remap = |id| map_id(&body_map, present_id(id)?);
    let mut scopes = rows(&a.scopes, |x, y| (x.body, x.scope).cmp(&(y.body, y.scope)))?;
    for s in &mut scopes {
        s.body = remap(s.body)?;
    }
    heap_sort(&mut scopes, |x, y| {
        (x.body, x.scope).cmp(&(y.body, y.scope))
    });
    let mut blocks = rows(&a.blocks, |x, y| (x.body, x.block).cmp(&(y.body, y.block)))?;
    for b in &mut blocks {
        b.body = remap(b.body)?;
    }
    heap_sort(&mut blocks, |x, y| {
        (x.body, x.block).cmp(&(y.body, y.block))
    });
    let mut statements = rows(&a.statements, |x, y| {
        (x.body, x.block, x.index).cmp(&(y.body, y.block, y.index))
    })?;
    for s in &mut statements {
        s.body = remap(s.body)?;
    }
    heap_sort(&mut statements, |x, y| {
        (x.body, x.block, x.index).cmp(&(y.body, y.block, y.index))
    });
    let mut terminators = rows(&a.terminators, |x, y| {
        (x.body, x.block).cmp(&(y.body, y.block))
    })?;
    for t in &mut terminators {
        t.body = remap(t.body)?;
    }
    heap_sort(&mut terminators, |x, y| {
        (x.body, x.block).cmp(&(y.body, y.block))
    });
    let mut edges = rows(&a.edges, |x, y| {
        (x.body, x.from_block, x.ordinal).cmp(&(y.body, y.from_block, y.ordinal))
    })?;
    for e in &mut edges {
        e.body = remap(e.body)?;
    }
    heap_sort(&mut edges, |x, y| {
        (x.body, x.from_block, x.ordinal).cmp(&(y.body, y.from_block, y.ordinal))
    });
    let mut spans = Vec::new();
    spans
        .try_reserve_exact(a.span_frames.len())
        .map_err(|_| Error::Limit("allocation"))?;
    for source in &a.span_frames {
        let mut label = String::new();
        label
            .try_reserve_exact(source.label.len())
            .map_err(|_| Error::Limit("allocation"))?;
        label.push_str(&source.label);
        spans.push(SpanFrame {
            body: source.body,
            owner_kind: source.owner_kind,
            span_state: source.span_state,
            depth: source.depth,
            primary: source.primary,
            secondary: source.secondary,
            source_id: source.source_id,
            start: source.start,
            end: source.end,
            expansion_kind: source.expansion_kind,
            label,
        });
    }
    for s in &mut spans {
        s.body = remap(s.body)?;
        if let Some(id) = s.source_id {
            if id != source_id {
                return Err(Error::Malformed("span source ID"));
            }
            s.source_id = Some(0);
        }
    }
    heap_sort(&mut spans, |x, y| {
        (x.body, x.owner_kind, x.primary, x.secondary, x.depth).cmp(&(
            y.body,
            y.owner_kind,
            y.primary,
            y.secondary,
            y.depth,
        ))
    });
    let mut ledgers = rows(&a.control_ledgers, |x, y| x.body.cmp(&y.body))?;
    for l in &mut ledgers {
        l.body = remap(l.body)?;
    }
    heap_sort(&mut ledgers, |x, y| x.body.cmp(&y.body));
    let c = Canonical {
        scopes,
        blocks,
        statements,
        terminators,
        edges,
        spans,
        ledgers,
    };
    validate(&c, a, &body_map, limits)?;
    Ok(c)
}

fn validate(
    c: &Canonical,
    a: &ControlArtifact,
    body_map: &[(u32, u32)],
    limits: &ControlLimits,
) -> Result<(), Error> {
    let bodies = a.base.bodies.len();
    if c.ledgers.len() != bodies || c.blocks.len() != c.terminators.len() {
        return Err(Error::Incomplete);
    }
    validate_spans(c, bodies, a.base.sources[0].byte_length, limits)?;
    for b in 0..bodies {
        let body = u32::try_from(b).map_err(|_| Error::Overflow)?;
        let scopes_begin = c.scopes.partition_point(|s| s.body < body);
        let scope_rows =
            &c.scopes[scopes_begin..scopes_begin + body_count(&c.scopes, body, |s| s.body)];
        let blocks_begin = c.blocks.partition_point(|r| r.body < body);
        let block_rows =
            &c.blocks[blocks_begin..blocks_begin + body_count(&c.blocks, body, |r| r.body)];
        if scope_rows.is_empty() || block_rows.is_empty() {
            return Err(Error::Incomplete);
        }
        for (i, s) in scope_rows.iter().enumerate() {
            if s.scope != u32::try_from(i).map_err(|_| Error::Overflow)?
                || (i == 0) != s.parent_scope.is_none()
                || s.parent_scope
                    .is_some_and(|p| usize::try_from(p).map_or(true, |n| n >= scope_rows.len()))
            {
                return Err(Error::Malformed("scope tree"));
            }
            if !has_chain(&c.spans, (body, 1, s.scope, 0))
                || s.inlined != has_chain(&c.spans, (body, 2, s.scope, 0))
            {
                return Err(Error::Incomplete);
            }
        }
        let mut colors = Vec::new();
        colors
            .try_reserve_exact(scope_rows.len())
            .map_err(|_| Error::Limit("allocation"))?;
        colors.resize(scope_rows.len(), 0_u8);
        let mut path = Vec::new();
        path.try_reserve_exact(scope_rows.len())
            .map_err(|_| Error::Limit("allocation"))?;
        for i in 0..scope_rows.len() {
            let mut at = Some(i);
            while let Some(n) = at {
                if colors[n] == 2 {
                    break;
                }
                if colors[n] == 1 {
                    return Err(Error::Malformed("scope cycle"));
                }
                colors[n] = 1;
                path.push(n);
                at = scope_rows[n].parent_scope.map(|p| p as usize);
            }
            for n in path.drain(..) {
                colors[n] = 2;
            }
        }
        let mut statement_sum = 0_usize;
        for (i, block) in block_rows.iter().enumerate() {
            if block.block != u32::try_from(i).map_err(|_| Error::Overflow)? {
                return Err(Error::Malformed("block index"));
            }
            let statements_begin = c
                .statements
                .partition_point(|s| (s.body, s.block) < (body, block.block));
            let statement_end = c
                .statements
                .partition_point(|s| (s.body, s.block) <= (body, block.block));
            let statements = &c.statements[statements_begin..statement_end];
            if statements.len()
                != usize::try_from(block.statement_count).map_err(|_| Error::Overflow)?
            {
                return Err(Error::Incomplete);
            }
            statement_sum = statement_sum
                .checked_add(statements.len())
                .ok_or(Error::Overflow)?;
            for (j, s) in statements.iter().enumerate() {
                if s.index != u32::try_from(j).map_err(|_| Error::Overflow)?
                    || !(1..=12).contains(&s.kind)
                    || usize::try_from(s.source_scope).map_or(true, |n| n >= scope_rows.len())
                    || !has_chain(&c.spans, (body, 3, block.block, s.index))
                {
                    return Err(Error::Malformed("statement partition"));
                }
            }
            let t = c
                .terminators
                .binary_search_by_key(&(body, block.block), |r| (r.body, r.block))
                .ok()
                .map(|n| &c.terminators[n])
                .ok_or(Error::Incomplete)?;
            validate_term(t)?;
            if usize::try_from(t.source_scope).map_or(true, |n| n >= scope_rows.len())
                || !has_chain(&c.spans, (body, 4, block.block, 0))
            {
                return Err(Error::Malformed("terminator source"));
            }
            let begin = c
                .edges
                .partition_point(|e| (e.body, e.from_block) < (body, block.block));
            let end = c
                .edges
                .partition_point(|e| (e.body, e.from_block) <= (body, block.block));
            for e in &c.edges[begin..end] {
                if usize::try_from(e.target_block).map_or(true, |n| n >= block_rows.len()) {
                    return Err(Error::Malformed("edge target"));
                }
            }
            check_edges(t, &c.edges[begin..end])?;
        }
        if statement_sum != body_count(&c.statements, body, |s| s.body)
            || body_count(&c.terminators, body, |t| t.body) != block_rows.len()
        {
            return Err(Error::Incomplete);
        }
        let ledger = &c.ledgers[b];
        if ledger.body != body {
            return Err(Error::Incomplete);
        }
        let actual = [
            scope_rows.len(),
            block_rows.len(),
            statement_sum,
            block_rows.len(),
            body_count(&c.edges, body, |e| e.body),
            body_count(&c.spans, body, |s| s.body),
        ];
        let pairs = [
            ledger.scopes,
            ledger.blocks,
            ledger.statements,
            ledger.terminators,
            ledger.edges,
            ledger.span_frames,
        ];
        for (p, n) in pairs.into_iter().zip(actual) {
            if p.visited != p.emitted
                || p.emitted != u64::try_from(n).map_err(|_| Error::Overflow)?
            {
                return Err(Error::Incomplete);
            }
        }
    }
    for s in &c.spans {
        let valid = match s.owner_kind {
            1 | 2 => c
                .scopes
                .binary_search_by_key(&(s.body, s.primary), |r| (r.body, r.scope))
                .ok()
                .is_some_and(|i| s.owner_kind == 1 || c.scopes[i].inlined),
            3 => c
                .statements
                .binary_search_by_key(&(s.body, s.primary, s.secondary), |r| {
                    (r.body, r.block, r.index)
                })
                .is_ok(),
            4 => c
                .terminators
                .binary_search_by_key(&(s.body, s.primary), |r| (r.body, r.block))
                .is_ok(),
            _ => false,
        };
        if !valid {
            return Err(Error::Malformed("orphan span chain"));
        }
    }
    let sites = crate::canonical_sites(
        &a.base,
        body_map,
        &[(a.base.sources[0].id, 0)],
        &limits.base,
    )?;
    for site in &sites {
        validate_site_join(c, site)?;
    }
    Ok(())
}

fn has_chain(spans: &[SpanFrame], key: (u32, u8, u32, u32)) -> bool {
    spans
        .binary_search_by_key(&(key.0, key.1, key.2, key.3, 0), |s| {
            (s.body, s.owner_kind, s.primary, s.secondary, s.depth)
        })
        .is_ok()
}

fn validate_site_join(c: &Canonical, site: &Site) -> Result<(), Error> {
    let stmt = c
        .statements
        .binary_search_by_key(
            &(site.body_id, site.basic_block, site.statement_index),
            |s| (s.body, s.block, s.index),
        )
        .ok()
        .map(|n| &c.statements[n])
        .ok_or(Error::Incomplete)?;
    if stmt.kind != 1 {
        return Err(Error::Malformed("site non-Assign statement"));
    }
    let span = c
        .spans
        .binary_search_by_key(
            &(site.body_id, 3, site.basic_block, site.statement_index, 0),
            |s| (s.body, s.owner_kind, s.primary, s.secondary, s.depth),
        )
        .ok()
        .map(|n| &c.spans[n])
        .ok_or(Error::Incomplete)?;
    if span.span_state != 1
        || span.source_id != Some(site.source_id)
        || span.start != site.start_byte
        || span.end != site.end_byte
    {
        return Err(Error::Malformed("site root-span mismatch"));
    }
    Ok(())
}
