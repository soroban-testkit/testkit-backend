//! Integration and unit tests for `soroban_testkit::core` error context enhancements.
//!
//! Verifies that `TestkitError` context carries operation and contract details
//! while preserving source error chains, machine-readable codes, and snapshot stability.

use soroban_testkit::core::TestkitError;
use std::error::Error as _;

#[test]
fn with_operation_formats_expected_context() {
    let err = TestkitError::AssertionFailed("balance underflow".into()).with_operation("withdraw");

    assert_eq!(
        err.to_string(),
        "operation 'withdraw': assertion failed: balance underflow"
    );
    assert_eq!(err.code(), "TESTKIT_ASSERTION_FAILED");
    assert_eq!(err.context(), Some("operation 'withdraw'"));
    assert_eq!(err.message(), "balance underflow");
    assert!(err.is_assertion_failed());
    assert!(!err.is_misuse());
}

#[test]
fn with_contract_formats_expected_context() {
    let contract_id = "CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC";
    let err = TestkitError::Misuse("uninitialized storage".into()).with_contract(contract_id);

    assert_eq!(
        err.to_string(),
        format!("contract '{contract_id}': misuse of testkit API: uninitialized storage")
    );
    assert_eq!(err.code(), "TESTKIT_MISUSE");
    assert_eq!(
        err.context(),
        Some(&format!("contract '{contract_id}'")[..])
    );
    assert_eq!(err.message(), "uninitialized storage");
    assert!(err.is_misuse());
    assert!(!err.is_decode_failed());
}

#[test]
fn with_operation_and_contract_combines_context_details() {
    let contract = "CA3D5KRYMCMCZMQN7SC7PB5EAL6HN5JIGOX264DHB2LBOOHGOHO66B";
    let err = TestkitError::DecodeFailed("expected U32, found Symbol".into())
        .with_operation_and_contract("get_nonce", contract);

    let expected_context = format!("operation 'get_nonce' on contract '{contract}'");
    assert_eq!(
        err.to_string(),
        format!("{expected_context}: failed to decode value: expected U32, found Symbol")
    );
    assert_eq!(err.code(), "TESTKIT_DECODE_FAILED");
    assert_eq!(err.context(), Some(expected_context.as_str()));
    assert_eq!(err.message(), "expected U32, found Symbol");
    assert!(err.is_decode_failed());
}

#[test]
fn context_method_returns_none_for_root_errors() {
    assert_eq!(TestkitError::assertion_failed("test").context(), None);
    assert_eq!(TestkitError::decode_failed("test").context(), None);
    assert_eq!(TestkitError::misuse("test").context(), None);
}

#[test]
fn nested_operation_and_contract_chains_preserve_source_chain() {
    let contract = "CCW67W7X7D3R2TDFZ2T3T3L54V74V4Q2K3Z6K6K6K6K6K6K6K6K6K6K6";
    let base = TestkitError::decode_failed("invalid ScVal discriminant");

    let err = base
        .with_operation("parse_token_metadata")
        .with_contract(contract)
        .with_context("loading contract registry");

    assert_eq!(
        err.to_string(),
        format!("loading contract registry: contract '{contract}': operation 'parse_token_metadata': failed to decode value: invalid ScVal discriminant")
    );

    // Verify source chain links
    let source1 = err.source().expect("first source must exist");
    assert_eq!(
        source1.to_string(),
        format!("contract '{contract}': operation 'parse_token_metadata': failed to decode value: invalid ScVal discriminant")
    );

    let source2 = source1.source().expect("second source must exist");
    assert_eq!(
        source2.to_string(),
        "operation 'parse_token_metadata': failed to decode value: invalid ScVal discriminant"
    );

    let source3 = source2.source().expect("third source must exist");
    assert_eq!(
        source3.to_string(),
        "failed to decode value: invalid ScVal discriminant"
    );
    assert!(source3.source().is_none());

    // Machine-readable code is preserved through all layers
    assert_eq!(err.code(), "TESTKIT_DECODE_FAILED");
}

#[test]
fn to_snapshot_formats_cleanly_with_operation_and_contract() {
    let err = TestkitError::assertion_failed("invariant violated: sum != total")
        .with_operation_and_contract("mint_batch", "CVOLT64EXAMPLE");

    let snapshot = err.to_snapshot();
    assert_eq!(
        snapshot,
        "[TESTKIT_ASSERTION_FAILED] operation 'mint_batch' on contract 'CVOLT64EXAMPLE': assertion failed: invariant violated: sum != total"
    );

    // Snapshot display aliases must match
    assert_eq!(err.render_snapshot(), snapshot);
    assert_eq!(err.snapshot(), snapshot);
    assert_eq!(err.snapshot_display(), snapshot);
}

#[test]
fn debug_representation_matches_display_with_context() {
    let err = TestkitError::misuse("cannot rollback committed block")
        .with_operation("commit_block")
        .with_contract("CLEDGER0001");

    assert_eq!(format!("{err:?}"), err.to_string());
}

#[test]
fn edge_cases_empty_and_special_characters_in_operation_and_contract() {
    // Empty strings
    let err_empty =
        TestkitError::assertion_failed("empty details").with_operation_and_contract("", "");
    assert_eq!(
        err_empty.to_string(),
        "operation '' on contract '': assertion failed: empty details"
    );
    assert_eq!(err_empty.context(), Some("operation '' on contract ''"));

    // Unicode and whitespace
    let err_unicode = TestkitError::misuse("invalid symbol")
        .with_operation_and_contract("transfer_💰", "Contract #42 (Stellar/Testnet)");
    assert_eq!(
        err_unicode.to_string(),
        "operation 'transfer_💰' on contract 'Contract #42 (Stellar/Testnet)': misuse of testkit API: invalid symbol"
    );
}

// ── Bug #462 regression: seeded address generation stable across call ordering ──

#[test]
fn token_call_before_address_does_not_shift_seeded_stream() {
    use soroban_testkit::core::TestEnv;

    let env_a = TestEnv::with_seed(462);
    let env_b = TestEnv::with_seed(462);

    // env_a: token first, then addresses
    let _token = env_a.token();
    let a1 = env_a.address();
    let a2 = env_a.address();

    // env_b: addresses only, no token
    let b1 = env_b.address();
    let b2 = env_b.address();

    assert_eq!(
        a1, b1,
        "first address after token() differs from plain first address — token() is advancing the stream"
    );
    assert_eq!(a2, b2, "second address shifted");
}

#[test]
fn address_sequence_identical_with_and_without_interleaved_tokens() {
    use soroban_testkit::core::TestEnv;

    let with_tokens = TestEnv::with_seed(1_000);
    let without_tokens = TestEnv::with_seed(1_000);

    let _t1 = with_tokens.token();
    let w1 = with_tokens.address();
    let _t2 = with_tokens.token();
    let w2 = with_tokens.address();
    let _t3 = with_tokens.token();

    let n1 = without_tokens.address();
    let n2 = without_tokens.address();

    assert_eq!(
        w1, n1,
        "interleaved token() before first address shifted stream"
    );
    assert_eq!(
        w2, n2,
        "interleaved token() between addresses shifted stream"
    );
}

#[test]
fn token_admin_is_distinct_from_all_testenv_generated_addresses() {
    // The admin must not appear in any address the TestEnv issues, and must
    // not collide with user-visible addresses.
    use soroban_testkit::core::TestEnv;

    let env = TestEnv::with_seed(2);
    let token = env.token();
    let addrs = env.addresses(10);

    let token_addr = token.address();
    for addr in &addrs {
        assert_ne!(
            addr, &token_addr,
            "TestToken contract address collided with a TestEnv-generated address"
        );
    }
}

// ── Issue #392: Deterministic environment metadata for failure reports ──

#[test]
fn failure_report_contains_deterministic_metadata() {
    use soroban_testkit::core::TestEnv;

    let env = TestEnv::with_seed(42);
    let meta = env.metadata();
    let report = meta.to_failure_report();

    assert!(report.contains("deterministic environment metadata:"));
    assert!(report.contains("ledger_timestamp: 0"));
    assert!(report.contains("ledger_sequence: 0"));
    assert!(report.contains("env_seed: 42"));

    let env_report = env.failure_report("assertion failed: invalid invariant");
    assert!(env_report.contains("assertion failed: invalid invariant"));
    assert!(env_report.contains("env_seed: 42"));

    let err = TestkitError::assertion_failed("unauthorized caller").with_env_metadata(&meta);
    assert!(err
        .to_string()
        .contains("environment metadata: [timestamp=0, sequence=0, seed=42]"));

    let err_report = err.to_failure_report(&meta);
    assert!(err_report.contains("unauthorized caller"));
    assert!(err_report.contains("env_seed: 42"));
}

// ── Issue #393: Reusable fixture builder for contract setup ──

#[test]
fn fixture_builder_constructs_configured_environment() {
    use soroban_testkit::core::{FixtureBuilder, TestEnv, TestFixture};

    let env: TestEnv = FixtureBuilder::<TestEnv>::new()
        .seed(77)
        .timestamp(500_000)
        .sequence_number(1234)
        .close_interval(10)
        .with_account_label("alice")
        .with_account_label("bob")
        .build();

    assert_eq!(env.seed(), 77);
    assert_eq!(env.now(), 500_000);
    assert_eq!(env.sequence(), 1234);
    assert_eq!(env.ledger_close_interval(), 10);
    assert!(env.address_for_label("alice").is_some());
    assert!(env.address_for_label("bob").is_some());

    // From trait builder
    let env2 = TestEnv::builder().seed(88).build();
    assert_eq!(env2.seed(), 88);

    // Direct helper constructor
    let env3 = TestEnv::fixture_builder().seed(99).build();
    assert_eq!(env3.seed(), 99);
}

#[test]
fn fixture_builder_rejects_invalid_configurations() {
    use soroban_testkit::core::{FixtureBuilder, TestEnv};

    // Zero close interval is invalid
    let err_interval = FixtureBuilder::<TestEnv>::new()
        .close_interval(0)
        .try_build();
    assert!(err_interval.is_err());
    assert!(err_interval.err().unwrap().is_misuse());

    // Empty or whitespace label is invalid
    let err_label = FixtureBuilder::<TestEnv>::new()
        .with_account_label("   ")
        .try_build();
    assert!(err_label.is_err());
    assert!(err_label.err().unwrap().is_misuse());
}

#[test]
fn fixture_builder_uses_one_constructor_and_preserves_fixture_setup() {
    use soroban_sdk::Address;
    use soroban_testkit::core::{FixtureBuilder, LedgerDefaults, TestEnv, TestFixture};

    struct FixtureProbe {
        env: TestEnv,
        first_address: Address,
    }

    impl TestFixture for FixtureProbe {
        fn from_env(env: TestEnv) -> Self {
            let first_address = env.address();
            Self { env, first_address }
        }

        fn test_env(&self) -> &TestEnv {
            &self.env
        }
    }

    let defaults = LedgerDefaults::new()
        .timestamp(500_000)
        .sequence_number(1234);
    let expected = TestEnv::with_ledger_defaults_and_seed(defaults.clone(), 77);
    let seeded: TestEnv = FixtureBuilder::new()
        .seed(77)
        .ledger_defaults(defaults)
        .build();

    assert_eq!(seeded.metadata().timestamp, expected.metadata().timestamp);
    assert_eq!(seeded.metadata().sequence, expected.metadata().sequence);
    assert_eq!(
        seeded.metadata().protocol_version,
        expected.metadata().protocol_version
    );
    assert_eq!(seeded.metadata().seed, expected.metadata().seed);
    assert_eq!(seeded.address(), expected.address());

    let unseeded_defaults = LedgerDefaults::new().timestamp(900_000);
    let fixture: FixtureProbe = FixtureBuilder::new()
        .ledger_defaults(unseeded_defaults.clone())
        .build();
    let expected =
        TestEnv::with_ledger_defaults_and_seed(unseeded_defaults, fixture.test_env().seed());
    assert_eq!(fixture.test_env().now(), 900_000);
    assert_eq!(fixture.test_env().generator_position(), 1);
    assert_eq!(fixture.first_address, expected.address());

    let default_env: TestEnv = FixtureBuilder::new().build();
    assert_eq!(default_env.now(), 0);
    assert_eq!(default_env.sequence(), 0);
    assert_eq!(default_env.generator_position(), 0);
}

#[test]
fn labels_normalize_edge_whitespace_and_preserve_interior_whitespace() {
    use soroban_testkit::core::{FixtureBuilder, TestEnv};

    let env = TestEnv::new();
    let alice = env.address_with_label(" \talice \t");
    assert_eq!(env.label_of(&alice), Some("alice".to_string()));
    assert_eq!(env.address_for_label("  alice\t"), Some(alice));

    let alice_smith = env.address_with_label("alice smith");
    assert_eq!(
        env.address_for_label(" alice smith "),
        Some(alice_smith.clone())
    );
    assert_eq!(env.address_for_label("alice  smith"), None);

    let fixture = FixtureBuilder::<TestEnv>::new()
        .with_account_label(" bob ")
        .build();
    assert!(fixture.address_for_label("bob").is_some());
}

#[test]
fn try_actors_rejects_late_duplicate_without_allocating_and_preserves_order() {
    use soroban_testkit::core::TestEnv;

    let mut names: Vec<String> = (0..4096).map(|i| format!("actor-{i}")).collect();
    names.push("actor-0".to_string());
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let env = TestEnv::new();

    let error = env.try_actors(&names).unwrap_err();
    assert_eq!(
        error.message(),
        "duplicate actor name \"actor-0\" in batch request"
    );
    assert_eq!(env.generator_position(), 0);

    let actors = env.try_actors(&["first", "second", "third"]).unwrap();
    assert_eq!(
        actors.iter().map(|actor| actor.name()).collect::<Vec<_>>(),
        vec!["first", "second", "third"]
    );
}

#[test]
fn address_iterator_hint_is_conservative_at_terminal_position() {
    use soroban_testkit::core::TestEnv;

    let env = TestEnv::with_seed(123);
    let mut iter = env.address_iter();
    iter.try_reset_to(u64::MAX - 1).unwrap();
    assert_eq!(iter.size_hint(), (0, None));

    let mut clone = iter.clone();
    assert!(clone.next().is_some());
    assert_eq!(env.generator_position(), u64::MAX);
    assert_eq!(iter.size_hint(), (0, None));
}

#[test]
#[should_panic(expected = "address counter exhausted")]
fn address_iterator_panics_after_terminal_counter_is_consumed() {
    use soroban_testkit::core::TestEnv;

    let env = TestEnv::with_seed(123);
    let mut iter = env.address_iter();
    iter.try_reset_to(u64::MAX - 1).unwrap();
    let mut clone = iter.clone();
    assert!(clone.next().is_some());
    let _ = iter.next();
}

// ── Issue #394: Explicit reset semantics for seeded generators ──

#[test]
fn generator_reset_reproduces_identical_stream() {
    use soroban_testkit::core::TestEnv;

    let env = TestEnv::with_seed(31415);
    assert_eq!(env.generator_position(), 0);

    let first_round = env.addresses(5);
    assert_eq!(env.generator_position(), 5);

    // Reset back to start
    env.reset_generator();
    assert_eq!(env.generator_position(), 0);

    let second_round = env.addresses(5);
    assert_eq!(first_round, second_round);

    // Try reset helper
    assert!(env.try_reset_generator().is_ok());
    assert_eq!(env.generator_position(), 0);

    // Position reset
    assert!(env.try_reset_generator_to(2).is_ok());
    assert_eq!(env.generator_position(), 2);
    let third_addr = env.address();
    assert_eq!(third_addr, first_round[2]);

    // Negative case: u64::MAX boundary fails cleanly
    let err = env.try_reset_generator_to(u64::MAX).unwrap_err();
    assert!(err.is_misuse());
    assert!(err.to_string().contains("exhausted position"));

    // AddressIter reset semantics
    let mut iter = env.address_iter();
    iter.reset();
    assert_eq!(iter.position(), 0);
    let iter_first = iter.next().unwrap();
    assert_eq!(iter_first, first_round[0]);
    assert_eq!(iter.position(), 1);

    iter.reset();
    assert_eq!(iter.position(), 0);
    assert_eq!(iter.next().unwrap(), first_round[0]);
}

// ── Issue #670: reset clears labels after a caught duplicate-label panic ──

#[test]
fn reset_clears_labels_after_a_caught_duplicate_label_panic() {
    use soroban_testkit::core::TestEnv;

    let mut env = TestEnv::with_seed(670);
    let alice = env.address_with_label("alice");

    // The duplicate panics while the label store lock is held, poisoning it.
    let duplicate = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        env.address_with_label("alice")
    }));
    assert!(duplicate.is_err());

    env.reset();
    assert_eq!(env.label_of(&alice), None);
    assert_eq!(env.address_for_label("alice"), None);

    // The label can be registered again, and later resets keep working.
    let alice_again = env.address_with_label("alice");
    assert_eq!(env.address_for_label("alice"), Some(alice_again.clone()));
    assert_eq!(env.label_of(&alice_again), Some("alice".to_string()));

    env.reset();
    assert_eq!(env.label_of(&alice_again), None);
    assert_eq!(env.address_for_label("alice"), None);
}

// ── Issue #671: checked batches preflight the remaining counter space ──

#[test]
fn checked_batches_fail_before_drawing_when_the_stream_cannot_cover_them() {
    use soroban_testkit::core::TestEnv;

    let env = TestEnv::with_seed(671);
    env.try_reset_generator_to(u64::MAX - 1).unwrap();

    let err = env.try_addresses(2).unwrap_err();
    assert!(err.is_misuse());
    assert!(err.to_string().contains("address counter exhausted"));
    assert_eq!(env.generator_position(), u64::MAX - 1);

    let err = env.checked_addresses(2).unwrap_err();
    assert!(err.is_misuse());
    assert_eq!(env.generator_position(), u64::MAX - 1);

    // The last single address can still be issued.
    let last = env.address();
    assert_eq!(env.generator_position(), u64::MAX);
    env.try_reset_generator_to(u64::MAX - 1).unwrap();
    assert_eq!(env.try_addresses(1).unwrap(), vec![last]);
}

// ── Issue #395: Assert independent TestEnv instances ──

#[test]
fn assert_independent_verifies_isolation() {
    use soroban_testkit::core::{assert_independent, check_independent, TestEnv};

    let a = TestEnv::new();
    let b = TestEnv::new();

    // Positive case: independent instances
    assert_independent(&a, &b);
    a.assert_independent(&b);
    assert!(check_independent(&a, &b).is_ok());

    // Negative case: same instance is not independent
    let err = check_independent(&a, &a).unwrap_err();
    assert!(err.is_assertion_failed());
    assert!(err.to_string().contains("same TestEnv instance"));
}

// ── Issue #669: Checked error for duplicate fixture account labels ───────────

#[test]
fn fixture_builder_try_build_rejects_exact_and_whitespace_duplicate_labels() {
    use soroban_testkit::core::TestEnv;

    let exact_err = TestEnv::fixture_builder()
        .with_account_label("owner")
        .with_account_label("owner")
        .try_build()
        .unwrap_err();
    assert!(exact_err.is_misuse());
    assert!(exact_err.to_string().contains("owner"));

    let ws_err = TestEnv::fixture_builder()
        .with_account_label("owner")
        .with_account_label("  owner  ")
        .try_build()
        .unwrap_err();
    assert!(ws_err.is_misuse());
    assert!(ws_err.to_string().contains("owner"));
}

#[test]
fn fixture_builder_valid_two_label_fixture_retains_insertion_order() {
    use soroban_testkit::core::TestEnv;

    let env = TestEnv::fixture_builder()
        .seed(669)
        .with_account_label("first")
        .with_account_label("second")
        .try_build()
        .expect("distinct labels should build");

    let reference = TestEnv::with_seed(669);
    let expected_first = reference.address();
    let expected_second = reference.address();

    assert_eq!(env.address_for_label("first"), Some(expected_first.clone()));
    assert_eq!(
        env.address_for_label("second"),
        Some(expected_second.clone())
    );
    assert_eq!(env.label_of(&expected_first), Some("first".to_string()));
    assert_eq!(env.label_of(&expected_second), Some("second".to_string()));
}

// ── Issue #672: Generator rewinds never alias two account labels ─────────────

#[test]
fn reset_generator_to_zero_evicts_stale_labels_and_keeps_lookups_consistent() {
    use soroban_testkit::core::TestEnv;

    let env = TestEnv::with_seed(672);
    let alice = env.address_with_label("alice");
    let bob = env.address_with_label("bob");

    env.reset_generator();

    // Stale labels at/after offset 0 are cleared on rewind.
    assert_eq!(env.address_for_label("alice"), None);
    assert_eq!(env.address_for_label("bob"), None);
    assert_eq!(env.label_of(&alice), None);
    assert_eq!(env.label_of(&bob), None);

    // Deterministic replay produces the same address under the new label only.
    let carol = env.address_with_label("carol");
    assert_eq!(carol, alice);
    assert_eq!(env.address_for_label("carol"), Some(carol.clone()));
    assert_eq!(env.label_of(&carol), Some("carol".to_string()));
    assert_eq!(env.address_for_label("alice"), None);
}

#[test]
fn reset_generator_to_labeled_offset_preserves_earlier_labels_and_evicts_later_ones() {
    use soroban_testkit::core::TestEnv;

    let env = TestEnv::with_seed(6720);
    let alice = env.address_with_label("alice"); // offset 0
    let bob = env.address_with_label("bob"); // offset 1
    let charlie = env.address_with_label("charlie"); // offset 2

    env.try_reset_generator_to(1)
        .expect("reset to offset 1 should succeed");

    // Offset 0 label is unaffected.
    assert_eq!(env.address_for_label("alice"), Some(alice.clone()));
    assert_eq!(env.label_of(&alice), Some("alice".to_string()));

    // Offsets >= 1 are evicted.
    assert_eq!(env.address_for_label("bob"), None);
    assert_eq!(env.address_for_label("charlie"), None);
    assert_eq!(env.label_of(&bob), None);
    assert_eq!(env.label_of(&charlie), None);

    // Replaying offset 1 with a new label keeps forward/reverse lookups consistent.
    let dave = env.address_with_label("dave");
    assert_eq!(dave, bob);
    assert_eq!(env.address_for_label("dave"), Some(dave.clone()));
    assert_eq!(env.label_of(&dave), Some("dave".to_string()));
    assert_eq!(env.address_for_label("bob"), None);
    assert_eq!(env.address_for_label("alice"), Some(alice));
}
