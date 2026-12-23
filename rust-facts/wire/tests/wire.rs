use libcpg_rust_fact_wire::control::{
    self, Block as ControlBlock, ControlArtifact, ControlLedger, ControlLimits, CountPair,
    Edge as ControlEdge, Scope as ControlScope, SpanFrame, Statement as ControlStatement,
    Terminator as ControlTerminator,
};
use libcpg_rust_fact_wire::{
    Artifact, Body, Error, Extension, Input, Ledger, Limits, Site, Source, TrustedSource, decode,
    encode, source_manifest_for_one,
};
use proptest::prelude::*;

fn control_fixture() -> (Vec<u8>, ControlArtifact, TrustedSource) {
    let (v1_golden, base, trusted) = independent_golden();
    let exact = |owner_kind, primary, secondary, start, end| SpanFrame {
        body: 0,
        owner_kind,
        span_state: 1,
        depth: 0,
        primary,
        secondary,
        source_id: Some(0),
        start,
        end,
        expansion_kind: 0,
        label: String::new(),
    };
    let pair = |n| CountPair {
        visited: n,
        emitted: n,
    };
    let a = ControlArtifact {
        base,
        scopes: vec![ControlScope {
            body: 0,
            scope: 0,
            parent_scope: None,
            inlined: false,
        }],
        blocks: vec![ControlBlock {
            body: 0,
            block: 0,
            statement_count: 2,
            is_cleanup: false,
        }],
        statements: vec![
            ControlStatement {
                body: 0,
                block: 0,
                index: 0,
                kind: 11,
                source_scope: 0,
            },
            ControlStatement {
                body: 0,
                block: 0,
                index: 1,
                kind: 1,
                source_scope: 0,
            },
        ],
        terminators: vec![ControlTerminator {
            body: 0,
            block: 0,
            kind: 5,
            term_flags: 0,
            source_scope: 0,
            call_class: 0,
            unwind_action: 0,
            assert_expected: 2,
            switch_type: 0,
            switch_bits: 0,
            declared_fn_def_hash: [0; 16],
            observed_target_count: 0,
        }],
        edges: vec![],
        span_frames: vec![
            exact(1, 0, 0, 0, 0),
            exact(3, 0, 0, 0, 0),
            exact(3, 0, 1, 240, 246),
            exact(4, 0, 0, 0, 0),
        ],
        control_ledgers: vec![ControlLedger {
            body: 0,
            scopes: pair(1),
            blocks: pair(1),
            statements: pair(2),
            terminators: pair(1),
            edges: pair(0),
            span_frames: pair(4),
        }],
    };
    (v1_golden, a, trusted)
}

#[test]
fn v2_control_round_trip_preserves_v1_golden() {
    let (v1_golden, a, trusted) = control_fixture();
    let limits = ControlLimits::qualification();
    let bytes = control::encode(&a, std::slice::from_ref(&trusted), &limits).unwrap();
    assert_eq!(&bytes[..8], b"LCPGRF2\0");
    assert_eq!(
        control::decode(&bytes, std::slice::from_ref(&trusted), &limits).unwrap(),
        a
    );
    assert_eq!(
        encode(&a.base, &[trusted], &Limits::local_test()).unwrap(),
        v1_golden
    );
}

#[test]
fn v2_all_terminator_families_and_optional_edges_round_trip() {
    // Every role targets the one extant block. This tests the wire grammar,
    // not path feasibility (which is deliberately outside the codec).
    type Case<'a> = (u16, u16, u8, u8, u8, u8, &'a [u16]);
    let cases: &[Case<'_>] = &[
        // kind, flags, unwind, call class, switch type, width, ordered roles
        (1, 0, 0, 0, 0, 0, &[1]),
        (2, 0, 0, 0, 3, 8, &[2, 3]),
        (3, 0, 0, 0, 0, 0, &[]),
        (4, 0, 3, 0, 0, 0, &[]),
        (5, 0, 0, 0, 0, 0, &[]),
        (6, 0, 0, 0, 0, 0, &[]),
        (7, 16, 5, 0, 0, 0, &[4, 5, 6]),
        (7, 0, 2, 0, 0, 0, &[4]),
        (8, 0, 5, 1, 0, 0, &[7, 8]),
        (8, 0, 2, 2, 0, 0, &[]),
        (9, 0, 0, 3, 0, 0, &[]),
        (10, 0, 5, 0, 0, 0, &[9, 10]),
        (11, 0, 0, 0, 0, 0, &[11, 12]),
        (12, 0, 0, 0, 0, 0, &[]),
        (13, 0, 0, 0, 0, 0, &[13, 14]),
        (14, 0, 5, 0, 0, 0, &[13, 15]),
        (15, 9, 5, 0, 0, 0, &[18, 16, 17]),
        (15, 10, 5, 0, 0, 0, &[16, 17]),
        (15, 1, 2, 0, 0, 0, &[18]),
        (15, 2, 2, 0, 0, 0, &[]),
    ];
    let limits = ControlLimits::qualification();
    for &(kind, flags, unwind, call_class, switch_type, switch_bits, roles) in cases {
        let (_, mut a, trusted) = control_fixture();
        let term = &mut a.terminators[0];
        term.kind = kind;
        term.term_flags = flags;
        term.unwind_action = unwind;
        term.call_class = call_class;
        term.switch_type = switch_type;
        term.switch_bits = switch_bits;
        term.assert_expected = if kind == 10 { 1 } else { 2 };
        term.declared_fn_def_hash = if call_class == 1 { [7; 16] } else { [0; 16] };
        term.observed_target_count = roles
            .iter()
            .filter(|&&role| !matches!(role, 5 | 8 | 10 | 15 | 17))
            .count() as u32;
        a.edges = roles
            .iter()
            .enumerate()
            .map(|(ordinal, &role)| ControlEdge {
                body: 0,
                from_block: 0,
                ordinal: ordinal as u32,
                target_block: 0,
                role,
                operational: !matches!(role, 14 | 15),
                switch_value: if role == 2 {
                    [255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
                } else {
                    [0; 16]
                },
            })
            .collect();
        a.control_ledgers[0].edges = CountPair {
            visited: a.edges.len() as u64,
            emitted: a.edges.len() as u64,
        };
        let bytes = control::encode(&a, std::slice::from_ref(&trusted), &limits)
            .unwrap_or_else(|e| panic!("encode kind {kind} roles {roles:?}: {e:?}"));
        assert_eq!(
            control::decode(&bytes, &[trusted], &limits).unwrap(),
            a,
            "kind {kind} roles {roles:?}"
        );
    }
}

#[test]
fn v2_rejects_absent_sentinel_as_present_id_and_missing_asm_fallthrough() {
    let limits = ControlLimits::qualification();
    for mutate in 0..4 {
        let (_, mut a, trusted) = control_fixture();
        match mutate {
            0 => a.base.sources[0].id = u32::MAX,
            1 => a.base.bodies[0].id = u32::MAX,
            2 => a.base.sites[0].local_id = u32::MAX,
            3 => a.span_frames[0].source_id = Some(u32::MAX),
            _ => unreachable!(),
        }
        assert!(
            control::encode(&a, &[trusted], &limits).is_err(),
            "sentinel mutant {mutate}"
        );
    }
    let (_, mut a, trusted) = control_fixture();
    a.terminators[0].kind = 15;
    a.terminators[0].term_flags = 1; // ordinary asm has mandatory fallthrough
    a.terminators[0].unwind_action = 2;
    a.terminators[0].observed_target_count = 1;
    a.edges.push(ControlEdge {
        body: 0,
        from_block: 0,
        ordinal: 0,
        target_block: 0,
        role: 16, // a label alone cannot satisfy fallthrough
        operational: true,
        switch_value: [0; 16],
    });
    a.control_ledgers[0].edges = CountPair {
        visited: 1,
        emitted: 1,
    };
    assert!(control::encode(&a, &[trusted], &limits).is_err());
}

#[test]
fn v2_duplicate_dangling_conflicting_and_oversized_rows_reject() {
    let limits = ControlLimits::qualification();
    for mutate in 0..6 {
        let (_, mut a, trusted) = control_fixture();
        match mutate {
            0 => a.scopes.push(a.scopes[0].clone()),
            1 => a.statements[0].source_scope = 99,
            2 => {
                a.terminators[0].kind = 1;
                a.terminators[0].observed_target_count = 1;
                a.edges.push(ControlEdge {
                    body: 0,
                    from_block: 0,
                    ordinal: 0,
                    target_block: 99,
                    role: 1,
                    operational: true,
                    switch_value: [0; 16],
                });
                a.control_ledgers[0].edges = CountPair {
                    visited: 1,
                    emitted: 1,
                };
            }
            3 => a.span_frames.push(a.span_frames[0].clone()),
            4 => a.span_frames[0].label = "x".repeat(limits.span_label_bytes + 1),
            5 => a.control_ledgers[0].blocks.emitted = 2,
            _ => unreachable!(),
        }
        assert!(
            control::encode(&a, &[trusted], &limits).is_err(),
            "structural mutant {mutate}"
        );
    }
    let (v1, _, trusted) = control_fixture();
    let bytes = independent_v2_golden(&v1);
    let mut tight = limits;
    tight.base.artifact_bytes = bytes.len() - 1;
    assert!(control::decode(&bytes, &[trusted], &tight).is_err());
}

// This v2 oracle assembles every byte from the independently assembled v1
// prefix and literal control rows. It never calls the production v2 encoder.
fn independent_v2_golden(v1: &[u8]) -> Vec<u8> {
    let old_commit = frame_offset(v1, 6);
    let mut payload = v1[96..old_commit].to_vec();
    let mut domain = |id: u16, count: u64| {
        let mut p = Vec::new();
        p.extend_from_slice(&id.to_le_bytes());
        p.extend_from_slice(&1_u16.to_le_bytes());
        p.extend_from_slice(&1_u16.to_le_bytes());
        p.extend_from_slice(&0_u16.to_le_bytes());
        p.extend_from_slice(&count.to_le_bytes());
        put_frame(&mut payload, 7, 1, &p);
    };
    domain(1, 1);
    domain(2, 4);
    domain(3, 5);
    let mut scope = Vec::new();
    scope.extend_from_slice(&0_u32.to_le_bytes());
    scope.extend_from_slice(&0_u32.to_le_bytes());
    scope.extend_from_slice(&u32::MAX.to_le_bytes());
    scope.extend_from_slice(&0_u16.to_le_bytes());
    scope.extend_from_slice(&0_u16.to_le_bytes());
    put_frame(&mut payload, 8, 1, &scope);
    let mut block = Vec::new();
    block.extend_from_slice(&0_u32.to_le_bytes());
    block.extend_from_slice(&0_u32.to_le_bytes());
    block.extend_from_slice(&2_u32.to_le_bytes());
    block.extend_from_slice(&[0, 0, 0, 0]);
    put_frame(&mut payload, 9, 1, &block);
    for (index, kind) in [(0_u32, 11_u16), (1, 1)] {
        let mut statement = Vec::new();
        statement.extend_from_slice(&0_u32.to_le_bytes());
        statement.extend_from_slice(&0_u32.to_le_bytes());
        statement.extend_from_slice(&index.to_le_bytes());
        statement.extend_from_slice(&kind.to_le_bytes());
        statement.extend_from_slice(&0_u16.to_le_bytes());
        statement.extend_from_slice(&0_u32.to_le_bytes());
        put_frame(&mut payload, 10, 1, &statement);
    }
    let mut terminator = Vec::new();
    terminator.extend_from_slice(&0_u32.to_le_bytes());
    terminator.extend_from_slice(&0_u32.to_le_bytes());
    terminator.extend_from_slice(&5_u16.to_le_bytes());
    terminator.extend_from_slice(&0_u16.to_le_bytes());
    terminator.extend_from_slice(&0_u32.to_le_bytes());
    terminator.extend_from_slice(&[0, 0, 2, 0, 0, 0, 0, 0]);
    terminator.extend_from_slice(&[0; 16]);
    terminator.extend_from_slice(&0_u32.to_le_bytes());
    assert_eq!(terminator.len(), 44);
    put_frame(&mut payload, 11, 1, &terminator);
    for (owner, secondary, start, end) in [
        (1_u8, 0_u32, 0_u64, 0_u64),
        (3, 0, 0, 0),
        (3, 1, 240, 246),
        (4, 0, 0, 0),
    ] {
        let mut span = Vec::new();
        span.extend_from_slice(&0_u32.to_le_bytes());
        span.extend_from_slice(&[owner, 1]);
        span.extend_from_slice(&0_u16.to_le_bytes());
        span.extend_from_slice(&0_u32.to_le_bytes());
        span.extend_from_slice(&secondary.to_le_bytes());
        span.extend_from_slice(&0_u32.to_le_bytes());
        span.extend_from_slice(&start.to_le_bytes());
        span.extend_from_slice(&end.to_le_bytes());
        span.extend_from_slice(&0_u16.to_le_bytes());
        span.extend_from_slice(&0_u16.to_le_bytes());
        assert_eq!(span.len(), 40);
        put_frame(&mut payload, 13, 1, &span);
    }
    let mut ledger = Vec::new();
    ledger.extend_from_slice(&0_u32.to_le_bytes());
    ledger.extend_from_slice(&1_u16.to_le_bytes());
    ledger.extend_from_slice(&1_u16.to_le_bytes());
    for n in [1_u64, 1, 2, 1, 0, 4] {
        ledger.extend_from_slice(&n.to_le_bytes());
        ledger.extend_from_slice(&n.to_le_bytes());
    }
    assert_eq!(ledger.len(), 104);
    put_frame(&mut payload, 14, 1, &ledger);
    let unit: [u8; 32] = v1[64..96].try_into().unwrap();
    let manifest: [u8; 32] = v1[old_commit + 8 + 32..old_commit + 8 + 64]
        .try_into()
        .unwrap();
    let mut commit = Vec::new();
    commit.extend_from_slice(&unit);
    commit.extend_from_slice(&manifest);
    commit.extend_from_slice(&0_u32.to_le_bytes());
    commit.extend_from_slice(&1_u16.to_le_bytes());
    commit.extend_from_slice(&0_u16.to_le_bytes());
    for n in [14_u64, 1, 1, 1, 1, 3, 1, 1, 2, 1, 0, 4, 1] {
        commit.extend_from_slice(&n.to_le_bytes());
    }
    assert_eq!(commit.len(), 176);
    put_frame(&mut payload, 6, 1, &commit);
    let mut out = Vec::new();
    out.extend_from_slice(b"LCPGRF2\0");
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&96_u32.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    out.extend_from_slice(&32_u32.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&sha(&payload));
    out.extend_from_slice(&unit);
    assert_eq!(out.len(), 96);
    out.extend_from_slice(&payload);
    out
}

#[test]
fn v2_independently_assembled_exact_golden() {
    let (v1, artifact, trusted) = control_fixture();
    let expected = independent_v2_golden(&v1);
    let actual = control::encode(
        &artifact,
        std::slice::from_ref(&trusted),
        &ControlLimits::qualification(),
    )
    .unwrap();
    assert_eq!(actual, expected);
    assert_eq!(
        control::decode(&expected, &[trusted], &ControlLimits::qualification()).unwrap(),
        artifact
    );
    assert_eq!(
        hex(&sha(&expected)),
        "dce2f5bc7c26f6d66b368ca8d58b57367a7f1009d8a78493786c4f5c27dadf47"
    );
}

fn nth_frame_offset(bytes: &[u8], tag: u16, nth: usize) -> usize {
    let mut at = 96;
    let mut seen = 0;
    while at < bytes.len() {
        let found = u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
        if found == tag {
            if seen == nth {
                return at;
            }
            seen += 1;
        }
        let n = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        at += 8 + n;
    }
    panic!("missing frame {tag} occurrence {nth}");
}

#[test]
fn v2_required_domain_join_count_span_and_ledger_mutants_fail_closed() {
    let (v1, _, trusted) = control_fixture();
    let golden = independent_v2_golden(&v1);
    let limits = ControlLimits::qualification();
    let mut mutants = Vec::new();
    let mut mutant = golden.clone();
    let at = nth_frame_offset(&mutant, 7, 1);
    mutant[at + 8 + 2] = 2; // unsupported domain revision
    mutants.push(mutant);
    let mut mutant = golden.clone();
    let at = nth_frame_offset(&mutant, 7, 2);
    mutant[at] = 15; // unknown required frame
    mutants.push(mutant);
    let mut mutant = golden.clone();
    let at = nth_frame_offset(&mutant, 8, 0);
    mutant[at + 8 + 8] = 0; // scope0 becomes its own parent
    mutants.push(mutant);
    let mut mutant = golden.clone();
    let at = nth_frame_offset(&mutant, 10, 1);
    mutant[at + 8 + 12] = 11; // SITE points at Nop, not Assign
    mutants.push(mutant);
    let mut mutant = golden.clone();
    let at = nth_frame_offset(&mutant, 11, 0);
    mutant[at + 8 + 40] = 1; // independently declared target count disagrees
    mutants.push(mutant);
    let mut mutant = golden.clone();
    let at = nth_frame_offset(&mutant, 13, 2);
    mutant[at + 8 + 5] = 4; // generated state with root expansion kind
    mutants.push(mutant);
    let mut mutant = golden.clone();
    let at = nth_frame_offset(&mutant, 13, 2);
    mutant[at + 8 + 20] = 239; // SITE root span begins at different byte
    mutants.push(mutant);
    let mut mutant = golden.clone();
    let at = nth_frame_offset(&mutant, 14, 0);
    mutant[at + 8 + 8] = 2; // scope visited != emitted/rows
    mutants.push(mutant);
    for (i, mutant) in mutants.iter_mut().enumerate() {
        recalc_payload_hash(mutant);
        assert!(
            control::decode(mutant, std::slice::from_ref(&trusted), &limits).is_err(),
            "mutant {i}"
        );
    }
    assert_eq!(
        decode(&golden, &[trusted], &Limits::local_test()),
        Err(Error::UnsupportedSchema)
    );
}

#[test]
fn v2_nonroot_scope_parent_outside_body_fails_closed() {
    let (_, mut artifact, trusted) = control_fixture();
    artifact.scopes.push(ControlScope {
        body: 0,
        scope: 1,
        parent_scope: Some(0),
        inlined: false,
    });
    let mut child_span = artifact.span_frames[0].clone();
    child_span.primary = 1;
    artifact.span_frames.push(child_span);
    artifact.span_frames.sort_by_key(|span| {
        (
            span.body,
            span.owner_kind,
            span.primary,
            span.secondary,
            span.depth,
        )
    });
    artifact.control_ledgers[0].scopes = CountPair {
        visited: 2,
        emitted: 2,
    };
    artifact.control_ledgers[0].span_frames = CountPair {
        visited: 5,
        emitted: 5,
    };
    let limits = ControlLimits::qualification();
    let mut wire = control::encode(&artifact, std::slice::from_ref(&trusted), &limits).unwrap();
    assert_eq!(
        control::decode(&wire, std::slice::from_ref(&trusted), &limits).unwrap(),
        artifact
    );
    let child_scope = nth_frame_offset(&wire, 8, 1);
    wire[child_scope + 8 + 8..child_scope + 8 + 12].copy_from_slice(&9_u32.to_le_bytes());
    recalc_payload_hash(&mut wire);
    assert_eq!(
        control::decode(&wire, &[trusted], &limits),
        Err(Error::Malformed("scope tree"))
    );
}

#[test]
fn v2_obsolete_terminator_length_partial_commit_and_caps_fail_closed() {
    let (v1, a, trusted) = control_fixture();
    let golden = independent_v2_golden(&v1);
    let limits = ControlLimits::qualification();
    let mut short = golden.clone();
    let term = nth_frame_offset(&short, 11, 0);
    short.drain(term + 8 + 40..term + 8 + 44);
    short[term + 4..term + 8].copy_from_slice(&40_u32.to_le_bytes());
    let payload_len = (short.len() - 96) as u64;
    short[16..24].copy_from_slice(&payload_len.to_le_bytes());
    recalc_payload_hash(&mut short);
    assert!(control::decode(&short, std::slice::from_ref(&trusted), &limits).is_err());
    assert!(
        control::decode(
            &golden[..golden.len() - 1],
            std::slice::from_ref(&trusted),
            &limits
        )
        .is_err()
    );
    let mut tight = limits;
    tight.span_frames = 3;
    assert!(control::encode(&a, std::slice::from_ref(&trusted), &tight).is_err());
    let mut wrong = trusted;
    wrong.bytes[0] ^= 1;
    assert!(control::decode(&golden, &[wrong], &limits).is_err());
}

#[test]
fn v2_max_depth_ancestry_and_rejection_teardown_on_64k_stack() {
    std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(|| {
            let (_, mut a, trusted) = control_fixture();
            a.span_frames.retain(|s| s.owner_kind != 1);
            for depth in 0_u16..256 {
                let root = depth == 255;
                a.span_frames.push(SpanFrame {
                    body: 0,
                    owner_kind: 1,
                    span_state: if root { 1 } else { 4 },
                    depth,
                    primary: 0,
                    secondary: 0,
                    source_id: root.then_some(0),
                    start: 0,
                    end: 0,
                    expansion_kind: if root { 0 } else { 1 },
                    label: if root { String::new() } else { "m".into() },
                });
            }
            a.control_ledgers[0].span_frames = CountPair {
                visited: 259,
                emitted: 259,
            };
            let limits = ControlLimits::qualification();
            let bytes = control::encode(&a, std::slice::from_ref(&trusted), &limits).unwrap();
            assert_eq!(
                control::decode(&bytes, std::slice::from_ref(&trusted), &limits)
                    .unwrap()
                    .span_frames
                    .len(),
                259
            );
            let mut broken = a;
            broken
                .span_frames
                .retain(|s| !(s.owner_kind == 1 && s.depth == 255));
            assert!(control::encode(&broken, &[trusted], &limits).is_err());
            drop(broken);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
#[ignore = "qualification-only: 262144 statements plus owner spans on a 64 KiB worker"]
fn v2_qualification_statement_cap_on_64k_stack() {
    std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(|| {
            const COUNT: usize = 262_144;
            let (_, mut a, trusted) = control_fixture();
            a.statements.clear();
            a.statements.try_reserve_exact(COUNT).unwrap();
            a.span_frames.retain(|s| s.owner_kind != 3);
            a.span_frames.try_reserve_exact(COUNT).unwrap();
            for index in 0..COUNT {
                let index = u32::try_from(index).unwrap();
                let site = index == 1;
                a.statements.push(ControlStatement {
                    body: 0,
                    block: 0,
                    index,
                    kind: if site { 1 } else { 11 },
                    source_scope: 0,
                });
                a.span_frames.push(SpanFrame {
                    body: 0,
                    owner_kind: 3,
                    span_state: 1,
                    depth: 0,
                    primary: 0,
                    secondary: index,
                    source_id: Some(0),
                    start: if site { 240 } else { 0 },
                    end: if site { 246 } else { 0 },
                    expansion_kind: 0,
                    label: String::new(),
                });
            }
            a.blocks[0].statement_count = COUNT as u32;
            a.control_ledgers[0].statements = CountPair {
                visited: COUNT as u64,
                emitted: COUNT as u64,
            };
            a.control_ledgers[0].span_frames = CountPair {
                visited: (COUNT + 2) as u64,
                emitted: (COUNT + 2) as u64,
            };
            let limits = ControlLimits::qualification();
            let bytes = control::encode(&a, std::slice::from_ref(&trusted), &limits).unwrap();
            assert!(bytes.len() < limits.base.artifact_bytes);
            let parsed = control::decode(&bytes, &[trusted], &limits).unwrap();
            assert_eq!(parsed.statements.len(), COUNT);
            assert_eq!(parsed.span_frames.len(), COUNT + 2);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
#[ignore = "qualification-only: 262144 typed SwitchInt edges on a 64 KiB worker"]
fn v2_qualification_edge_cap_on_64k_stack() {
    std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(|| {
            const COUNT: usize = 262_144;
            let (_, mut a, trusted) = control_fixture();
            a.terminators[0].kind = 2;
            a.terminators[0].switch_type = 4;
            a.terminators[0].switch_bits = 128;
            a.terminators[0].observed_target_count = COUNT as u32;
            a.edges.try_reserve_exact(COUNT).unwrap();
            for ordinal in 0..COUNT - 1 {
                a.edges.push(libcpg_rust_fact_wire::control::Edge {
                    body: 0,
                    from_block: 0,
                    ordinal: ordinal as u32,
                    target_block: 0,
                    role: 2,
                    operational: true,
                    switch_value: (ordinal as u128).to_le_bytes(),
                });
            }
            a.edges.push(libcpg_rust_fact_wire::control::Edge {
                body: 0,
                from_block: 0,
                ordinal: (COUNT - 1) as u32,
                target_block: 0,
                role: 3,
                operational: true,
                switch_value: [0; 16],
            });
            a.control_ledgers[0].edges = CountPair {
                visited: COUNT as u64,
                emitted: COUNT as u64,
            };
            let limits = ControlLimits::qualification();
            let bytes = control::encode(&a, std::slice::from_ref(&trusted), &limits).unwrap();
            let parsed = control::decode(&bytes, &[trusted], &limits).unwrap();
            assert_eq!(parsed.edges.len(), COUNT);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
#[ignore = "qualification-only: 524288 span frames on a 64 KiB worker"]
fn v2_qualification_span_cap_on_64k_stack() {
    std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(|| {
            const STATEMENTS: usize = 262_143;
            const SPANS: usize = 524_288;
            let (_, mut a, trusted) = control_fixture();
            a.statements.clear();
            a.statements.try_reserve_exact(STATEMENTS).unwrap();
            a.span_frames.clear();
            a.span_frames.try_reserve_exact(SPANS).unwrap();
            let generated = |owner_kind, primary, secondary| SpanFrame {
                body: 0,
                owner_kind,
                span_state: 4,
                depth: 0,
                primary,
                secondary,
                source_id: None,
                start: 0,
                end: 0,
                expansion_kind: 4,
                label: String::new(),
            };
            let root = |owner_kind, primary, secondary, depth, start, end| SpanFrame {
                body: 0,
                owner_kind,
                span_state: 1,
                depth,
                primary,
                secondary,
                source_id: Some(0),
                start,
                end,
                expansion_kind: 0,
                label: String::new(),
            };
            a.span_frames.push(generated(1, 0, 0));
            a.span_frames.push(root(1, 0, 0, 1, 0, 0));
            for index in 0..STATEMENTS {
                let index = u32::try_from(index).unwrap();
                let site = index == 1;
                a.statements.push(ControlStatement {
                    body: 0,
                    block: 0,
                    index,
                    kind: if site { 1 } else { 11 },
                    source_scope: 0,
                });
                if !site {
                    a.span_frames.push(generated(3, 0, index));
                }
                a.span_frames.push(root(
                    3,
                    0,
                    index,
                    u16::from(!site),
                    if site { 240 } else { 0 },
                    if site { 246 } else { 0 },
                ));
            }
            a.span_frames.push(root(4, 0, 0, 0, 0, 0));
            assert_eq!(a.span_frames.len(), SPANS);
            a.blocks[0].statement_count = STATEMENTS as u32;
            a.control_ledgers[0].statements = CountPair {
                visited: STATEMENTS as u64,
                emitted: STATEMENTS as u64,
            };
            a.control_ledgers[0].span_frames = CountPair {
                visited: SPANS as u64,
                emitted: SPANS as u64,
            };
            let limits = ControlLimits::qualification();
            let bytes = control::encode(&a, std::slice::from_ref(&trusted), &limits).unwrap();
            let parsed = control::decode(&bytes, &[trusted], &limits).unwrap();
            assert_eq!(parsed.span_frames.len(), SPANS);
        })
        .unwrap()
        .join()
        .unwrap();
}

// Property names C0-C8 and C9 are extracted from the Rocq and TLC models,
// respectively, by verify_control_formal.sh.
proptest! {
    #[test]
    fn prop_c0_version_domains(major in 3_u16..1000) {
        let (v1, _, trusted) = control_fixture();
        let mut bytes = independent_v2_golden(&v1);
        bytes[8..10].copy_from_slice(&major.to_le_bytes());
        prop_assert_eq!(control::decode(&bytes, &[trusted], &ControlLimits::qualification()), Err(Error::UnsupportedSchema));
    }

    #[test]
    fn prop_c1_identity(index in 0_usize..300) {
        let (v1, _, mut trusted) = control_fixture();
        let bytes = independent_v2_golden(&v1);
        trusted.bytes[index] = b'y';
        prop_assert!(control::decode(&bytes, &[trusted], &ControlLimits::qualification()).is_err());
    }

    #[test]
    fn prop_c2_roster_remap(body_id in 1_u32..10_000, source_id in 1_u32..10_000) {
        let (v1, mut a, trusted) = control_fixture();
        a.base.bodies[0].id = body_id;
        a.base.sites[0].body_id = body_id;
        a.base.sites[0].source_id = source_id;
        a.base.ledgers[0].body_id = body_id;
        a.base.sources[0].id = source_id;
        for s in &mut a.scopes { s.body = body_id; }
        for b in &mut a.blocks { b.body = body_id; }
        for s in &mut a.statements { s.body = body_id; }
        for t in &mut a.terminators { t.body = body_id; }
        for s in &mut a.span_frames {
            s.body = body_id;
            s.source_id = Some(source_id);
        }
        for l in &mut a.control_ledgers { l.body = body_id; }
        let actual = control::encode(&a, &[trusted], &ControlLimits::qualification());
        prop_assert_eq!(actual, Ok(independent_v2_golden(&v1)));
    }

    #[test]
    fn prop_c3_scopes(parent in 0_u32..10_000) {
        let (_, mut a, trusted) = control_fixture();
        a.scopes[0].parent_scope = Some(parent);
        prop_assert!(control::encode(&a, &[trusted], &ControlLimits::qualification()).is_err());
    }

    #[test]
    fn prop_c4_partition_site(non_assign in 2_u16..=12) {
        let (_, mut a, trusted) = control_fixture();
        a.statements[1].kind = non_assign;
        prop_assert!(control::encode(&a, &[trusted], &ControlLimits::qualification()).is_err());
    }

    #[test]
    fn prop_c5_edges(declared_count in 1_u32..1000) {
        let (_, mut a, trusted) = control_fixture();
        a.terminators[0].observed_target_count = declared_count;
        prop_assert!(control::encode(&a, &[trusted], &ControlLimits::qualification()).is_err());
    }

    #[test]
    fn prop_c6_span_chains(depth in 1_u16..256) {
        let (_, mut a, trusted) = control_fixture();
        a.span_frames[2].depth = depth;
        prop_assert!(control::encode(&a, &[trusted], &ControlLimits::qualification()).is_err());
    }

    #[test]
    fn prop_c7_ledgers(wrong in 3_u64..1000) {
        let (_, mut a, trusted) = control_fixture();
        a.control_ledgers[0].statements.emitted = wrong;
        prop_assert!(control::encode(&a, &[trusted], &ControlLimits::qualification()).is_err());
    }

    #[test]
    fn prop_c8_permutation_bytes(reverse_inputs in any::<bool>(), reverse_statements in any::<bool>(), reverse_spans in any::<bool>()) {
        let (v1, mut a, trusted) = control_fixture();
        if reverse_inputs { a.base.inputs.reverse(); }
        if reverse_statements { a.statements.reverse(); }
        if reverse_spans { a.span_frames.reverse(); }
        prop_assert_eq!(control::encode(&a, &[trusted], &ControlLimits::qualification()), Ok(independent_v2_golden(&v1)));
    }

    #[test]
    fn prop_c9_fail_closed_partial(failed_gate in 0_u8..7, truncate_at in 0_usize..1024) {
        let (v1, _, mut trusted) = control_fixture();
        let mut bytes = independent_v2_golden(&v1);
        let mut limits = ControlLimits::qualification();
        match failed_gate {
            0 => bytes[8..10].copy_from_slice(&3_u16.to_le_bytes()),
            1 => {
                let at = nth_frame_offset(&bytes, 7, 0);
                bytes[at + 8 + 4] = 0;
                recalc_payload_hash(&mut bytes);
            }
            2 => trusted.bytes[0] ^= 1,
            3 => {
                let at = nth_frame_offset(&bytes, 10, 1);
                bytes[at + 8 + 12] = 11;
                recalc_payload_hash(&mut bytes);
            }
            4 => {
                let at = nth_frame_offset(&bytes, 14, 0);
                bytes[at + 8 + 8] = 2;
                recalc_payload_hash(&mut bytes);
            }
            5 => limits.scopes = 0,
            6 => bytes[96] ^= 1,
            _ => unreachable!(),
        }
        prop_assert!(control::decode(&bytes, std::slice::from_ref(&trusted), &limits).is_err());
        let full = independent_v2_golden(&v1);
        let cut = truncate_at % full.len();
        prop_assert!(control::decode(&full[..cut], &[trusted], &ControlLimits::qualification()).is_err());
    }
}

#[test]
fn one_source_manifest_helper_matches_independent_golden_and_rejects_wrong_bytes() {
    let (_, artifact, trusted) = independent_golden();
    let digest = source_manifest_for_one(&artifact.sources[0], &trusted, &Limits::local_test())
        .expect("golden source manifest");
    let expected = artifact
        .inputs
        .iter()
        .find(|input| input.kind == 12)
        .expect("INPUT 12");
    assert_eq!(digest.as_slice(), expected.value.as_slice());
    let mut corrupted = trusted;
    corrupted.bytes[0] ^= 1;
    assert_eq!(
        source_manifest_for_one(&artifact.sources[0], &corrupted, &Limits::local_test()),
        Err(Error::SourceMismatch)
    );
}
use sha2::{Digest, Sha256};

fn sha(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn source() -> TrustedSource {
    TrustedSource {
        path_label: "positive.rs".into(),
        bytes: vec![b'x'; 300],
    }
}

fn put_frame(out: &mut Vec<u8>, tag: u16, flags: u16, payload: &[u8]) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
}
fn put_input(out: &mut Vec<u8>, kind: u16, ordinal: u32, value: &[u8]) {
    let mut p = Vec::new();
    p.extend_from_slice(&kind.to_le_bytes());
    p.extend_from_slice(&ordinal.to_le_bytes());
    p.extend_from_slice(&(value.len() as u32).to_le_bytes());
    p.extend_from_slice(value);
    put_frame(out, 1, 1, &p);
}
fn input(kind: u16, ordinal: u32, value: impl Into<Vec<u8>>) -> Input {
    Input {
        kind,
        ordinal,
        value: value.into(),
    }
}
fn env(name: &str, value: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(&(value.len() as u32).to_le_bytes());
    out.extend_from_slice(value);
    out
}

// This builder writes the wire bytes field-by-field without calling the production encoder.
// Its fixed, hand-inspectable row values and the separate SITE vector are known-answer controls.
fn independent_golden() -> (Vec<u8>, Artifact, TrustedSource) {
    let trusted = source();
    let source_hash = sha(&trusted.bytes);
    let mut source_frame = Vec::new();
    let mut source_row = Vec::new();
    source_row.extend_from_slice(&0_u32.to_le_bytes());
    source_row.extend_from_slice(&source_hash);
    source_row.extend_from_slice(&300_u64.to_le_bytes());
    source_row.push(1);
    source_row.extend_from_slice(&11_u32.to_le_bytes());
    source_row.extend_from_slice(b"positive.rs");
    put_frame(&mut source_frame, 2, 1, &source_row);
    let manifest = sha(&[b"LCPGRF1/source-manifest\0".as_slice(), &source_frame].concat());

    let mut input_frames = Vec::new();
    let inputs = vec![
        input(1, 0, [1]),
        input(2, 0, [0x22; 20]),
        input(3, 0, b"rustc 1.100.0-nightly"),
        input(4, 0, [0x44; 32]),
        input(5, 0, [0x55; 32]),
        input(6, 0, b"x86_64-unknown-linux-gnu"),
        input(7, 0, 2024_u16.to_le_bytes()),
        input(8, 0, b"golden"),
        input(9, 0, [1]),
        input(10, 0, b"rustc"),
        input(11, 0, env("LC_ALL", b"C")),
        input(12, 0, manifest),
        input(13, 0, b"LLVM 21"),
        input(14, 0, [0xee; 32]),
    ];
    for i in &inputs {
        put_input(&mut input_frames, i.kind, i.ordinal, &i.value);
    }
    let unit = sha(&[
        b"LCPGRF1/unit-identity\0".as_slice(),
        &input_frames,
        &source_frame,
    ]
    .concat());

    let mut body_row = Vec::new();
    body_row.extend_from_slice(&0_u32.to_le_bytes());
    body_row.extend_from_slice(&[0xbb; 16]);
    body_row.push(1);
    body_row.extend_from_slice(&1_u32.to_le_bytes());
    body_row.push(b'f');
    let mut body_frame = Vec::new();
    put_frame(&mut body_frame, 3, 1, &body_row);

    // Independently specified in T2 note 15038: 8-byte frame header + 44-byte SITE.
    const SITE_HEX: &str = "040001002c000000000000000000000001000000000000000100000000000000f000000000000000f60000000000000001010100";
    let site_frame: Vec<u8> = SITE_HEX
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u8::from_str_radix(core::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect();
    assert_eq!(site_frame.len(), 52);
    assert_eq!(
        hex(&sha(&site_frame)),
        "bb1c151bc23f6e7a6c857698781ea0d3b60ded30319ab0e5b98c97d42c97ab3b"
    );

    let mut ledger_frame = Vec::new();
    let mut ledger = Vec::new();
    ledger.extend_from_slice(&0_u32.to_le_bytes());
    ledger.extend_from_slice(&1_u16.to_le_bytes());
    ledger.extend_from_slice(&1_u16.to_le_bytes());
    ledger.extend_from_slice(&1_u64.to_le_bytes());
    ledger.extend_from_slice(&1_u64.to_le_bytes());
    ledger.extend_from_slice(&0_u64.to_le_bytes());
    put_frame(&mut ledger_frame, 5, 1, &ledger);
    let mut commit_frame = Vec::new();
    let mut commit = Vec::new();
    commit.extend_from_slice(&unit);
    commit.extend_from_slice(&manifest);
    commit.extend_from_slice(&0_u32.to_le_bytes());
    commit.extend_from_slice(&1_u16.to_le_bytes());
    commit.extend_from_slice(&1_u16.to_le_bytes());
    for n in [14_u64, 1, 1, 1, 1, 1, 0] {
        commit.extend_from_slice(&n.to_le_bytes());
    }
    assert_eq!(commit.len(), 128);
    put_frame(&mut commit_frame, 6, 1, &commit);

    let payload = [
        input_frames,
        source_frame,
        body_frame,
        site_frame,
        ledger_frame,
        commit_frame,
    ]
    .concat();
    let mut expected = Vec::new();
    expected.extend_from_slice(b"LCPGRF1\0");
    expected.extend_from_slice(&1_u16.to_le_bytes());
    expected.extend_from_slice(&0_u16.to_le_bytes());
    expected.extend_from_slice(&96_u32.to_le_bytes());
    expected.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    expected.extend_from_slice(&19_u32.to_le_bytes());
    expected.extend_from_slice(&0_u32.to_le_bytes());
    expected.extend_from_slice(&sha(&payload));
    expected.extend_from_slice(&unit);
    assert_eq!(expected.len(), 96);
    expected.extend_from_slice(&payload);

    let artifact = Artifact {
        minor: 0,
        inputs,
        sources: vec![Source {
            id: 0,
            sha256: source_hash,
            byte_length: 300,
            path_label: trusted.path_label.clone(),
        }],
        bodies: vec![Body {
            id: 0,
            opaque_def_path_hash: [0xbb; 16],
            diagnostic_name: "f".into(),
        }],
        sites: vec![Site {
            body_id: 0,
            basic_block: 0,
            statement_index: 1,
            operand_index: 0,
            local_id: 1,
            source_id: 0,
            start_byte: 240,
            end_byte: 246,
            relation: 1,
        }],
        ledgers: vec![Ledger {
            body_id: 0,
            visited_eligible: 1,
            emitted_rows: 1,
            excluded_scanned_use_sites: 0,
        }],
        extensions: vec![],
    };
    (expected, artifact, trusted)
}

fn limits() -> Limits {
    Limits::local_test()
}
fn recalc_payload_hash(bytes: &mut [u8]) {
    let payload_hash = sha(&bytes[96..]);
    bytes[32..64].copy_from_slice(&payload_hash);
}
fn frame_offset(bytes: &[u8], tag: u16) -> usize {
    let mut at = 96;
    while at < bytes.len() {
        let found = u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
        if found == tag {
            return at;
        }
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        at += 8 + size;
    }
    panic!("missing frame {tag}");
}

#[test]
fn exact_independent_site_and_complete_artifact() {
    let (expected, a, src) = independent_golden();
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()).unwrap(),
        expected
    );
    assert_eq!(decode(&expected, &[src], &limits()).unwrap(), a);
    // Fixed digest guards the complete independent construction, not a round trip.
    assert_eq!(
        hex(&sha(&expected)),
        "a1d939d88f06cbcc90935a410969c15b4c2837d480be42f7814fba89fbd2721c"
    );
}

#[test]
fn row_permutation_and_id_reassignment() {
    let (expected, mut a, src) = independent_golden();
    a.sources[0].id = 91;
    a.bodies[0].id = 42;
    a.sites[0].source_id = 91;
    a.sites[0].body_id = 42;
    a.ledgers[0].body_id = 42;
    a.inputs.reverse();
    assert_eq!(encode(&a, &[src], &limits()).unwrap(), expected);
}

#[test]
fn optional_minor_and_required_addition() {
    let (_, mut a, src) = independent_golden();
    a.minor = 1;
    a.extensions.push(Extension {
        tag: 0x8000,
        payload: vec![7, 8, 9],
    });
    let bytes = encode(&a, std::slice::from_ref(&src), &limits()).unwrap();
    assert_eq!(
        decode(&bytes, std::slice::from_ref(&src), &limits()).unwrap(),
        a
    );
    let mut bad = bytes;
    let extension_header = bad.windows(2).position(|w| w == [0x00, 0x80]).unwrap();
    bad[extension_header + 2] = 1; // optional becomes unknown required
    recalc_payload_hash(&mut bad);
    assert_eq!(
        decode(&bad, &[src], &limits()),
        Err(Error::UnsupportedSchema)
    );
}

#[test]
fn malformed_truncated_digest_and_noncanonical_order() {
    let (golden, a, src) = independent_golden();
    let mut wrong = golden.clone();
    wrong[0] = 0;
    assert_eq!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::UnsupportedSchema)
    );
    let mut wrong = golden.clone();
    wrong[8] = 2;
    assert_eq!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::UnsupportedSchema)
    );
    let mut wrong = golden.clone();
    wrong[96] ^= 1;
    assert!(matches!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::Integrity(_))
    ));
    assert_eq!(
        decode(
            &golden[..golden.len() - 1],
            std::slice::from_ref(&src),
            &limits()
        ),
        Err(Error::Truncated)
    );
    let mut wrong = golden.clone();
    wrong.extend_from_slice(&[0]);
    assert_eq!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::Truncated)
    );
    let mut wrong = golden.clone();
    wrong[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::Limit("frames"))
    );
    let mut wrong = golden.clone();
    wrong[28..32].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::UnsupportedSchema)
    );
    let mut wrong = golden.clone();
    wrong[96 + 8 + 2..96 + 8 + 6].copy_from_slice(&1_u32.to_le_bytes());
    recalc_payload_hash(&mut wrong);
    assert!(decode(&wrong, std::slice::from_ref(&src), &limits()).is_err());
    assert_eq!(encode(&a, &[src], &limits()).unwrap(), golden);
}

#[test]
fn duplicate_conflicting_dangling_and_ledger_rejected() {
    let (_, mut a, src) = independent_golden();
    a.sites.push(a.sites[0].clone());
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("duplicate site key"))
    );
    a.sites[1].relation = 2;
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("duplicate site key"))
    );
    a.sites.pop();
    a.sites[0].body_id = 77;
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("dangling ID"))
    );
    a.sites[0].body_id = 0;
    a.sites[0].source_id = 77;
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("dangling ID"))
    );
    a.sites[0].source_id = 0;
    a.sites[0].end_byte = 301;
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("site out of source"))
    );
    a.sites[0].end_byte = 246;
    a.ledgers[0].visited_eligible = 2;
    assert_eq!(encode(&a, &[src], &limits()), Err(Error::Incomplete));
}

#[test]
fn source_identity_inputs_caps_and_forgery() {
    let (golden, mut a, src) = independent_golden();
    let mut other = src.clone();
    other.bytes[0] = b'y';
    assert_eq!(
        decode(&golden, &[other], &limits()),
        Err(Error::SourceMismatch)
    );
    a.sources[0].sha256 = [0; 32];
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::SourceMismatch)
    );
    a.sources[0].sha256 = sha(&src.bytes);
    let mut small = limits();
    small.artifact_bytes = golden.len() - 1;
    assert_eq!(
        decode(&golden, std::slice::from_ref(&src), &small),
        Err(Error::Limit("artifact bytes"))
    );
    let mut small = limits();
    small.label_bytes = 3;
    assert!(matches!(
        decode(&golden, std::slice::from_ref(&src), &small),
        Err(Error::Limit(_))
    ));
    let mut small = limits();
    small.sites = 0;
    assert!(matches!(
        decode(&golden, std::slice::from_ref(&src), &small),
        Err(Error::Limit(_))
    ));
    let mut a2 = a.clone();
    a2.inputs
        .iter_mut()
        .find(|i| i.kind == 10)
        .unwrap()
        .value
        .push(b'!');
    let argv_changed = encode(&a2, std::slice::from_ref(&src), &limits()).unwrap();
    assert_ne!(&argv_changed[64..96], &golden[64..96]);
    let mut a2 = a.clone();
    a2.inputs.iter_mut().find(|i| i.kind == 2).unwrap().value[0] ^= 1;
    let compiler_changed = encode(&a2, std::slice::from_ref(&src), &limits()).unwrap();
    assert_ne!(&compiler_changed[64..96], &golden[64..96]);
    let mut a2 = a;
    a2.inputs.iter_mut().find(|i| i.kind == 12).unwrap().value[0] ^= 1;
    assert!(matches!(
        encode(&a2, &[src], &limits()),
        Err(Error::Integrity(_))
    ));
}

#[test]
fn encoder_preflights_actual_lengths_before_sorting_or_source_scan() {
    let (_, a, src) = independent_golden();
    let mut small = limits();
    small.inputs = a.inputs.len() - 1;
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &small),
        Err(Error::Limit("inputs"))
    );
    let mut oversized = a.clone();
    oversized
        .inputs
        .iter_mut()
        .find(|i| i.kind == 10)
        .unwrap()
        .value = vec![b'a'; 1_000];
    small = limits();
    small.value_bytes = 100;
    assert_eq!(
        encode(&oversized, std::slice::from_ref(&src), &small),
        Err(Error::Limit("input value"))
    );
    let mut oversized = a.clone();
    oversized.bodies[0].diagnostic_name = "x".repeat(1_000);
    small = limits();
    small.label_bytes = 100;
    assert_eq!(
        encode(&oversized, std::slice::from_ref(&src), &small),
        Err(Error::Limit("body label"))
    );
    let mut oversized = a.clone();
    oversized.minor = 1;
    oversized.extensions.push(Extension {
        tag: 0x8001,
        payload: vec![7; 1_000],
    });
    small = limits();
    small.extension_bytes = 100;
    assert_eq!(
        encode(&oversized, std::slice::from_ref(&src), &small),
        Err(Error::Limit("extension"))
    );
    let mut oversized_source = src.clone();
    oversized_source.bytes = vec![b'\r'; 100_000];
    small = limits();
    small.total_source_bytes = 300;
    assert_eq!(
        encode(&a, &[oversized_source], &small),
        Err(Error::Limit("total source bytes"))
    );
    small.total_source_bytes = 299;
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &small),
        Err(Error::Limit("total source bytes"))
    );
}

#[test]
fn semantic_frame_tampering_and_source_profile() {
    let (golden, mut a, src) = independent_golden();
    let mut bad = golden.clone();
    let site = frame_offset(&bad, 4);
    // The source reference is the sixth u32 in the fixed SITE row.
    bad[site + 8 + 20..site + 8 + 24].copy_from_slice(&99_u32.to_le_bytes());
    recalc_payload_hash(&mut bad);
    assert_eq!(
        decode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("dangling ID"))
    );
    let mut bad = golden.clone();
    let ledger = frame_offset(&bad, 5);
    bad[ledger + 8 + 8..ledger + 8 + 16].copy_from_slice(&2_u64.to_le_bytes());
    recalc_payload_hash(&mut bad);
    assert_eq!(
        decode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Incomplete)
    );
    let mut bad = golden.clone();
    let source_frame = frame_offset(&bad, 2);
    bad[source_frame + 8 + 4] ^= 1; // forged source digest
    recalc_payload_hash(&mut bad);
    assert!(decode(&bad, std::slice::from_ref(&src), &limits()).is_err());
    a.inputs.push(a.inputs[0].clone());
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("duplicate singleton"))
    );
    a.inputs.pop();
    let mut crlf = src.clone();
    crlf.bytes[0] = b'\r';
    assert_eq!(
        encode(&a, &[crlf], &limits()),
        Err(Error::UnsupportedSchema)
    );
    let mut bom = src;
    bom.bytes[0..3].copy_from_slice(&[0xef, 0xbb, 0xbf]);
    assert_eq!(encode(&a, &[bom], &limits()), Err(Error::UnsupportedSchema));
    let mut non_utf8 = source();
    non_utf8.bytes[0] = 0xff;
    assert_eq!(
        encode(&a, &[non_utf8], &limits()),
        Err(Error::UnsupportedSchema)
    );
}

#[test]
fn malformed_lengths_flags_enums_labels_and_registry_fail_closed() {
    let (golden, a, src) = independent_golden();
    let mut bad = golden.clone();
    bad[16..24].copy_from_slice(&u64::MAX.to_le_bytes());
    assert_eq!(
        decode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Truncated)
    );
    let mut bad = golden.clone();
    bad[100..104].copy_from_slice(&u32::MAX.to_le_bytes()); // first frame payload length
    recalc_payload_hash(&mut bad);
    assert_eq!(
        decode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Truncated)
    );
    let mut bad = golden.clone();
    bad[98] = 0; // known INPUT required bit removed
    recalc_payload_hash(&mut bad);
    assert_eq!(
        decode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::UnsupportedSchema)
    );
    let mut bad = golden.clone();
    let site = frame_offset(&bad, 4);
    bad[site + 8 + 41] = 3; // unknown relation code
    recalc_payload_hash(&mut bad);
    assert!(decode(&bad, std::slice::from_ref(&src), &limits()).is_err());
    let mut bad = golden.clone();
    let source_frame = frame_offset(&bad, 2);
    bad[source_frame + 8 + 49] = 0xff; // invalid UTF-8 path label
    recalc_payload_hash(&mut bad);
    assert_eq!(
        decode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("non-UTF8 string"))
    );
    let mut missing = a.clone();
    missing.inputs.retain(|i| i.kind != 14);
    assert_eq!(
        encode(&missing, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("missing singleton"))
    );
    let mut wrong = a;
    wrong.inputs.iter_mut().find(|i| i.kind == 1).unwrap().value = vec![2];
    assert_eq!(
        encode(&wrong, &[src], &limits()),
        Err(Error::UnsupportedSchema)
    );
}

#[test]
fn terminal_commit_and_ledger_mutations_fail_closed() {
    let (golden, a, src) = independent_golden();
    let commit = frame_offset(&golden, 6);
    for offset in [64_usize, 68, 70, 72, 80, 88, 96, 104, 112, 120] {
        let mut bad = golden.clone();
        bad[commit + 8 + offset] ^= 1;
        recalc_payload_hash(&mut bad);
        assert_eq!(
            decode(&bad, std::slice::from_ref(&src), &limits()),
            Err(Error::Incomplete),
            "commit offset {offset}"
        );
    }
    let mut missing = a.clone();
    missing.ledgers.clear();
    assert_eq!(
        encode(&missing, std::slice::from_ref(&src), &limits()),
        Err(Error::Incomplete)
    );
    let mut duplicate = a.clone();
    duplicate.ledgers.push(duplicate.ledgers[0].clone());
    assert_eq!(
        encode(&duplicate, std::slice::from_ref(&src), &limits()),
        Err(Error::Incomplete)
    );
    let mut bad = golden;
    let ledger = frame_offset(&bad, 5);
    bad[ledger + 8 + 6] = 2; // status Incomplete inside a Complete artifact
    recalc_payload_hash(&mut bad);
    assert_eq!(decode(&bad, &[src], &limits()), Err(Error::Incomplete));
}

#[test]
fn duplicate_keys_and_optional_extension_order_are_rejected() {
    let (_, a, src) = independent_golden();
    let mut bad = a.clone();
    bad.bodies.push(Body {
        id: 0,
        opaque_def_path_hash: [0xcc; 16],
        diagnostic_name: "h".into(),
    });
    assert_eq!(
        encode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("duplicate ID"))
    );
    let mut bad = a.clone();
    bad.bodies.push(Body {
        id: 2,
        opaque_def_path_hash: [0xbb; 16],
        diagnostic_name: "other".into(),
    });
    assert_eq!(
        encode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("duplicate body key"))
    );
    let mut bad = a.clone();
    bad.sources.push(bad.sources[0].clone());
    assert_eq!(
        encode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::UnsupportedSchema)
    );
    let mut ext = a;
    ext.minor = 1;
    ext.extensions.push(Extension {
        tag: 0x8000,
        payload: vec![1],
    });
    ext.extensions.push(Extension {
        tag: 0x8001,
        payload: vec![2],
    });
    let canonical = encode(&ext, std::slice::from_ref(&src), &limits()).unwrap();
    let mut reversed = ext.clone();
    reversed.extensions.reverse();
    assert_eq!(
        encode(&reversed, std::slice::from_ref(&src), &limits()).unwrap(),
        canonical
    );
    let mut wrong = canonical.clone();
    let first = frame_offset(&wrong, 0x8000);
    let second = frame_offset(&wrong, 0x8001);
    let saved = wrong[first..first + 9].to_vec();
    let other = wrong[second..second + 9].to_vec();
    wrong[first..first + 9].copy_from_slice(&other);
    wrong[second..second + 9].copy_from_slice(&saved);
    recalc_payload_hash(&mut wrong);
    assert_eq!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::NonCanonical)
    );
    ext.extensions.push(ext.extensions[0].clone());
    assert_eq!(
        encode(&ext, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("duplicate extension"))
    );
    let mut small = limits();
    small.extensions = 1;
    assert_eq!(
        decode(&canonical, &[src], &small),
        Err(Error::Limit("extensions"))
    );
}

#[test]
fn numeric_site_sort_and_multi_body_ledger() {
    let (_, mut a, src) = independent_golden();
    a.bodies.push(Body {
        id: 72,
        opaque_def_path_hash: [0xaa; 16],
        diagnostic_name: "g".into(),
    });
    a.sites[0].basic_block = 256;
    a.sites.push(Site {
        body_id: 0,
        basic_block: 1,
        statement_index: 0,
        operand_index: 0,
        local_id: 2,
        source_id: 0,
        start_byte: 10,
        end_byte: 11,
        relation: 2,
    });
    a.ledgers[0].visited_eligible = 2;
    a.ledgers[0].emitted_rows = 2;
    a.ledgers.push(Ledger {
        body_id: 72,
        visited_eligible: 0,
        emitted_rows: 0,
        excluded_scanned_use_sites: 3,
    });
    let bytes = encode(&a, std::slice::from_ref(&src), &limits()).unwrap();
    let decoded = decode(&bytes, std::slice::from_ref(&src), &limits()).unwrap();
    assert_eq!(decoded.sites.len(), 2);
    assert_eq!(decoded.sites[0].body_id, 1); // [aa] sorts before [bb], both sites remain in [bb]
    assert_eq!(decoded.sites[0].basic_block, 1);
    assert_eq!(decoded.sites[1].basic_block, 256);
    let mut permuted = a;
    permuted.bodies.reverse();
    permuted.sites.reverse();
    permuted.ledgers.reverse();
    permuted.inputs.reverse();
    assert_eq!(encode(&permuted, &[src], &limits()).unwrap(), bytes);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    // Rocq S7: canonical bytes depend on site membership and exact identity,
    // not on the callback's visitation order. The production codec sorts the
    // complete structured SITE key and validates the matching body ledger.
    #[test]
    fn s7_site_row_permutation_does_not_change_canonical_bytes(
        count in 0usize..64,
        keys in prop::collection::vec(any::<u32>(), 64),
    ) {
        let (_, mut artifact, source) = independent_golden();
        artifact.sites.clear();
        for n in 0..count {
            artifact.sites.push(Site {
                body_id: 0,
                basic_block: n as u32,
                statement_index: n as u32,
                operand_index: 0,
                local_id: n as u32,
                source_id: 0,
                start_byte: n as u64,
                end_byte: n as u64 + 1,
                relation: if n % 2 == 0 { 1 } else { 2 },
            });
        }
        artifact.ledgers[0].visited_eligible = count as u64;
        artifact.ledgers[0].emitted_rows = count as u64;
        let canonical = encode(&artifact, std::slice::from_ref(&source), &limits()).unwrap();
        artifact.sites.sort_unstable_by_key(|site| keys[site.basic_block as usize]);
        let permuted = encode(&artifact, &[source], &limits()).unwrap();
        prop_assert_eq!(permuted, canonical);
    }
}

#[test]
fn shallow_stack_encode_decode_error_teardown() {
    let (golden, mut a, src) = independent_golden();
    // Wide flat table exercises iteration/sort/teardown without recursive row values.
    a.sites.clear();
    for n in 0..1_000 {
        a.sites.push(Site {
            body_id: 0,
            basic_block: n,
            statement_index: 0,
            operand_index: 0,
            local_id: n,
            source_id: 0,
            start_byte: 0,
            end_byte: 1,
            relation: 1,
        });
    }
    a.ledgers[0].visited_eligible = 1_000;
    a.ledgers[0].emitted_rows = 1_000;
    let handle = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || {
            let bytes = encode(&a, std::slice::from_ref(&src), &limits()).unwrap();
            assert_eq!(
                decode(&bytes, std::slice::from_ref(&src), &limits())
                    .unwrap()
                    .sites
                    .len(),
                1_000
            );
            let mut bad = bytes;
            let commit = frame_offset(&bad, 6);
            bad[commit + 8 + 72..commit + 8 + 80].copy_from_slice(&2_u64.to_le_bytes());
            recalc_payload_hash(&mut bad);
            assert_eq!(decode(&bad, &[src], &limits()), Err(Error::Incomplete));
            assert!(!golden.is_empty());
        })
        .unwrap();
    handle.join().unwrap();
}
