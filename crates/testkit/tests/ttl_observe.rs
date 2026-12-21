//! Tests for the TTL observation, renewal, ordering and bound helpers
//! (issues #704–#707).

use std::cell::Cell;

use soroban_sdk::{contract, contractimpl, symbol_short, Address, Env, Symbol};
use soroban_testkit::core::TestEnv;
use soroban_testkit::ttl::{
    assert_idempotent_renewal, assert_ttl_within, observe_ttl, plan_renewals, IdempotentRenewalError,
    ObservePhase, StorageKind, TtlBoundError, TtlTimeline,
};

#[contract]
struct Store;

#[contractimpl]
impl Store {
    pub fn set_persistent(env: Env, key: Symbol, value: i128) {
        env.storage().persistent().set(&key, &value);
    }
}

fn register(env: &TestEnv) -> Address {
    env.env().register(Store, ())
}

fn persistent_ttl(env: &TestEnv, contract: &Address, key: Symbol) -> u32 {
    env.ttl_of(contract, StorageKind::Persistent, key)
}

fn timeline(current: u32, expires_at: u32) -> TtlTimeline {
    TtlTimeline {
        kind: StorageKind::Persistent,
        current_sequence: current,
        expires_at_sequence: expires_at,
        ttl_remaining: expires_at.saturating_sub(current),
    }
}

// ─── #706 ─────────────────────────────────────────────────────────────────────

#[test]
fn observe_returns_a_non_copy_value_with_before_and_after_ttl() {
    let env = TestEnv::new();
    let id = register(&env);
    let key = symbol_short!("k");
    env.env().as_contract(&id, || {
        Store::set_persistent(env.env().clone(), key, 1);
    });

    let observed = observe_ttl(&env, &id, StorageKind::Persistent, key, || {
        std::vec![1u8, 2, 3]
    })
    .expect("entry exists");

    assert_eq!(observed.value, std::vec![1u8, 2, 3]);
    assert_eq!(observed.before, observed.after);
}

#[test]
fn observe_invokes_the_closure_exactly_once() {
    let env = TestEnv::new();
    let id = register(&env);
    let key = symbol_short!("k");
    env.env().as_contract(&id, || {
        Store::set_persistent(env.env().clone(), key, 1);
    });
    let calls = Cell::new(0u32);

    observe_ttl(&env, &id, StorageKind::Persistent, key, || calls.set(calls.get() + 1))
        .expect("entry exists");

    assert_eq!(calls.get(), 1);
}

#[test]
fn a_failed_initial_read_reports_before_and_never_runs_the_closure() {
    let env = TestEnv::new();
    let id = register(&env);
    let calls = Cell::new(0u32);

    let err = observe_ttl(&env, &id, StorageKind::Persistent, symbol_short!("missing"), || {
        calls.set(calls.get() + 1)
    })
    .unwrap_err();

    assert_eq!(err.phase, ObservePhase::Before);
    assert_eq!(calls.get(), 0);
}

// ─── #707 ─────────────────────────────────────────────────────────────────────

#[test]
fn a_renewal_that_extends_once_and_then_no_ops_passes() {
    let env = TestEnv::new();
    let id = register(&env);
    let key = symbol_short!("k");
    env.env().as_contract(&id, || {
        Store::set_persistent(env.env().clone(), key, 1);
    });
    let initial = persistent_ttl(&env, &id, key);
    let threshold = initial + 1;
    let extend_to = initial + 500;

    let result = assert_idempotent_renewal(&env, &id, StorageKind::Persistent, key, || {
        env.env().as_contract(&id, || {
            env.env()
                .storage()
                .persistent()
                .extend_ttl(&key, threshold, extend_to);
        });
    });

    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn a_first_renewal_that_does_not_extend_is_reported_as_the_first_call() {
    let env = TestEnv::new();
    let id = register(&env);
    let key = symbol_short!("k");
    env.env().as_contract(&id, || {
        Store::set_persistent(env.env().clone(), key, 1);
    });

    let result = assert_idempotent_renewal(&env, &id, StorageKind::Persistent, key, || {});

    assert!(matches!(
        result,
        Err(IdempotentRenewalError::FirstCallDidNotExtend { .. })
    ));
}

// ─── #705 ─────────────────────────────────────────────────────────────────────

#[test]
fn renewals_are_ordered_by_deadline_with_stable_ties_and_due_entries_first() {
    // Current sequence differs across the entries, and two share a deadline.
    let entries = [
        ("b", timeline(50, 100)),  // renew by 80, tie with "a"
        ("a", timeline(90, 100)),  // renew by 80, tie with "b"
        ("c", timeline(10, 200)),  // renew by 180
        ("d", timeline(5, 10)),    // lead 50 underflows to renew by 0: already due
    ];

    let plans = plan_renewals(&entries, 20);

    let order: Vec<&str> = plans.iter().map(|p| p.label).collect();
    assert_eq!(order, vec!["d", "b", "a", "c"]);
    assert!(plans[0].due, "the already-due entry is flagged");
    assert!(!plans[3].due);
}

#[test]
fn a_lead_longer_than_the_deadline_does_not_underflow() {
    let entries = [("only", timeline(0, 5))];

    let plans = plan_renewals(&entries, u32::MAX);

    assert_eq!(plans[0].renew_by_sequence, 0);
    assert!(plans[0].due);
}

// ─── #704 ─────────────────────────────────────────────────────────────────────

#[test]
fn bounds_are_inclusive_at_both_endpoints() {
    let env = TestEnv::new();
    let id = register(&env);
    let key = symbol_short!("k");
    env.env().as_contract(&id, || {
        Store::set_persistent(env.env().clone(), key, 1);
    });
    let ttl = persistent_ttl(&env, &id, key);

    assert!(assert_ttl_within(&env, &id, StorageKind::Persistent, key, ttl, ttl).is_ok());
    assert!(assert_ttl_within(&env, &id, StorageKind::Persistent, key, 0, ttl).is_ok());
    assert!(assert_ttl_within(&env, &id, StorageKind::Persistent, key, ttl, u32::MAX).is_ok());
}

#[test]
fn a_lifetime_outside_the_range_is_reported_as_out_of_range() {
    let env = TestEnv::new();
    let id = register(&env);
    let key = symbol_short!("k");
    env.env().as_contract(&id, || {
        Store::set_persistent(env.env().clone(), key, 1);
    });
    let ttl = persistent_ttl(&env, &id, key);

    let short = assert_ttl_within(&env, &id, StorageKind::Persistent, key, ttl + 1, ttl + 10);
    let long = assert_ttl_within(&env, &id, StorageKind::Persistent, key, 0, ttl - 1);

    assert!(matches!(short, Err(TtlBoundError::OutOfRange { .. })));
    assert!(matches!(long, Err(TtlBoundError::OutOfRange { .. })));
}

#[test]
fn inverted_bounds_are_reported_separately_from_a_missing_key() {
    let env = TestEnv::new();
    let id = register(&env);

    let err = assert_ttl_within(&env, &id, StorageKind::Persistent, symbol_short!("missing"), 10, 5)
        .unwrap_err();

    assert!(matches!(err, TtlBoundError::InvertedBounds { min: 10, max: 5 }));
}

#[test]
fn a_missing_key_is_reported_as_missing() {
    let env = TestEnv::new();
    let id = register(&env);

    let err = assert_ttl_within(&env, &id, StorageKind::Persistent, symbol_short!("missing"), 0, 10)
        .unwrap_err();

    assert!(matches!(err, TtlBoundError::Missing(_)));
}
