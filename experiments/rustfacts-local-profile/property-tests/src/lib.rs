//! Executable refinement checks for the TLA+/Rocq local-profile gate.
//!
//! The shell script under test is the real admission decision primitive.
//! Test oracles below are direct translations of the named formal invariants,
//! not copies of the shell implementation's control flow.

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use std::fs;
    use std::path::PathBuf;
    use std::process::{Command, Output};

    fn gate(args: &[String]) -> Output {
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("property-tests has a parent")
            .join("profile_gate.sh");
        Command::new("bash")
            .arg(script)
            .args(args)
            .output()
            .expect("execute profile gate")
    }

    fn reserve_args(
        memory: u64,
        minimum_memory: u64,
        root: u64,
        minimum_root: u64,
        temp: u64,
        minimum_temp: u64,
    ) -> Vec<String> {
        [
            "reserve".to_owned(),
            memory.to_string(),
            minimum_memory.to_string(),
            root.to_string(),
            minimum_root.to_string(),
            temp.to_string(),
            minimum_temp.to_string(),
        ]
        .to_vec()
    }

    fn final_args(flags: [bool; 6], service: u8, capture: u8) -> Vec<String> {
        let [
            compiler,
            source,
            overflowed,
            cancelled,
            children_gone,
            evidence,
        ] = flags;
        [
            "final".to_owned(),
            u8::from(compiler).to_string(),
            u8::from(source).to_string(),
            service.to_string(),
            capture.to_string(),
            u8::from(overflowed).to_string(),
            u8::from(cancelled).to_string(),
            u8::from(children_gone).to_string(),
            u8::from(evidence).to_string(),
        ]
        .to_vec()
    }

    fn expected_final(flags: [bool; 6], service: u8, capture: u8) -> bool {
        let [
            compiler,
            source,
            overflowed,
            cancelled,
            children_gone,
            evidence,
        ] = flags;
        compiler
            && source
            && service == 0
            && capture == 0
            && !overflowed
            && !cancelled
            && children_gone
            && evidence
    }

    // Rocq reserves_sound, admit_complete and admit_rejects_missing_gate.
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn reserve_gate_matches_arbitrary_threshold_theorem(
            memory in 0u64..100_000_000,
            minimum_memory in 0u64..100_000_000,
            root in 0u64..100_000_000,
            minimum_root in 0u64..100_000_000,
            temp in 0u64..100_000_000,
            minimum_temp in 0u64..100_000_000,
        ) {
            let expected = memory >= minimum_memory
                && root >= minimum_root
                && temp >= minimum_temp;
            let output = gate(&reserve_args(
                memory, minimum_memory, root, minimum_root, temp, minimum_temp,
            ));
            prop_assert_eq!(output.status.code(), Some(if expected { 0 } else { 125 }));
        }

        // TLC AdmittedRequiresIdentity, AdmittedRequiresServiceAndCapture,
        // AdmittedExcludesOverflowAndCancel, AdmittedRequiresCleanupAndEvidence.
        #[test]
        fn final_gate_matches_formal_conjunction(
            flags in prop::array::uniform6(any::<bool>()),
            service in any::<u8>(),
            capture in any::<u8>(),
        ) {
            let expected = expected_final(flags, service, capture);
            let output = gate(&final_args(flags, service, capture));
            prop_assert_eq!(output.status.success(), expected);
            prop_assert_ne!(output.status.code(), Some(2));
        }
    }

    #[test]
    fn each_reserve_boundary_is_inclusive_and_one_below_rejects() {
        let minimums = [33_554_432_u64, 20_971_520, 8_388_608];
        for axis in 0..3 {
            for offset in [-1_i64, 0, 1] {
                let mut available = minimums;
                available[axis] = minimums[axis].checked_add_signed(offset).unwrap();
                let output = gate(&reserve_args(
                    available[0],
                    minimums[0],
                    available[1],
                    minimums[1],
                    available[2],
                    minimums[2],
                ));
                assert_eq!(output.status.code(), Some(if offset < 0 { 125 } else { 0 }));
            }
        }
    }

    #[test]
    fn every_boolean_admission_combination_is_checked() {
        for mask in 0u16..64 {
            let flags = std::array::from_fn(|bit| (mask & (1 << bit)) != 0);
            for (service, capture) in [(0, 0), (0, 101), (101, 0), (101, 101)] {
                let output = gate(&final_args(flags, service, capture));
                assert_eq!(
                    output.status.success(),
                    expected_final(flags, service, capture)
                );
            }
        }
    }

    #[test]
    fn malformed_inputs_cannot_be_admitted() {
        for args in [
            vec!["reserve".to_owned(), "-1".to_owned()],
            vec!["reserve".to_owned(), "18446744073709551616".to_owned()],
            vec!["reserve".to_owned(), "01".to_owned()],
            vec!["final".to_owned(), "2".to_owned()],
            vec!["final".to_owned(), "0".to_owned()],
            vec!["unknown".to_owned()],
        ] {
            let output = gate(&args);
            assert_eq!(output.status.code(), Some(2));
        }
    }

    #[test]
    fn maximum_supported_unsigned_threshold_is_exact() {
        let max = i64::MAX as u64;
        let accepted = gate(&reserve_args(max, max, max, max, max, max));
        assert_eq!(accepted.status.code(), Some(0));
        let rejected = gate(&reserve_args(max - 1, max, max, max, max, max));
        assert_eq!(rejected.status.code(), Some(125));
        let malformed = gate(&reserve_args(max + 1, max, max, max, max, max));
        assert_eq!(malformed.status.code(), Some(2));
    }

    #[test]
    fn every_missing_identity_or_cleanup_gate_rejects() {
        let all_good = [true, true, false, false, true, true];
        assert_eq!(gate(&final_args(all_good, 0, 0)).status.code(), Some(0));
        for bit in 0..6 {
            let mut flags = all_good;
            flags[bit] = !flags[bit];
            assert_eq!(gate(&final_args(flags, 0, 0)).status.code(), Some(125));
        }
    }

    #[test]
    fn actual_source_validator_rejects_every_changed_fixture() {
        let profile_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("property-tests has a parent")
            .to_path_buf();
        let checker = profile_dir.join("profile_source_check.sh");
        let fixture_names = ["typed_probe.rs", "positive.rs", "negative.rs"];
        for changed in fixture_names {
            let scratch = tempfile::tempdir().expect("private fixture directory");
            for name in fixture_names {
                fs::copy(profile_dir.join(name), scratch.path().join(name))
                    .expect("copy checked-in fixture");
            }
            let accepted = Command::new("bash")
                .arg(&checker)
                .arg(scratch.path())
                .output()
                .expect("execute source checker");
            assert_eq!(accepted.status.code(), Some(0));
            let mut bytes = fs::read(scratch.path().join(changed)).expect("read fixture");
            bytes.push(b'\n');
            fs::write(scratch.path().join(changed), bytes).expect("mutate private fixture");
            let rejected = Command::new("bash")
                .arg(&checker)
                .arg(scratch.path())
                .output()
                .expect("execute source checker");
            assert_eq!(rejected.status.code(), Some(125));
        }
    }
}
