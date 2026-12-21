//! Regression coverage for `TestToken`'s two amount units, the Stellar Asset
//! Contract admin authorization the double mocks (and the ones it deliberately
//! does not), and the checked unit-conversion helpers.
//!
//! Unit terminology (see `soroban_testkit::tokens` module docs):
//! - **whole units** — only `mint`.
//! - **base units** (stroops, `10^7` per whole unit) — `mint_raw`, `balance`,
//!   `assert_balance`, `total_tracked`.

use std::cell::Cell;
use std::panic::{self, AssertUnwindSafe};

use soroban_sdk::token::TokenClient;
use soroban_testkit::core::TestEnv;
use soroban_testkit::tokens::{
    base_to_whole_units, base_to_whole_units_exact, whole_to_base_units, TokenMetadata,
};

#[test]
fn mint_takes_whole_units_while_balance_reports_base_units() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();

    token.mint(&alice, 100);

    // `mint` converted whole units to base units at the protocol's 7 decimals.
    assert_eq!(token.balance(&alice), 100 * 10i128.pow(7));
    token.assert_balance(&alice, 1_000_000_000);
}

#[test]
fn mint_and_mint_raw_differ_by_exactly_one_ten_pow_decimals() {
    let env = TestEnv::new();
    let token = env.token();
    let whole = env.address();
    let raw = env.address();

    token.mint(&whole, 1);
    token.mint_raw(&raw, 1);

    assert_eq!(token.balance(&whole), token.balance(&raw) * 10i128.pow(7));
}

#[test]
fn total_tracked_accumulates_in_base_units() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();

    token.mint(&alice, 1);
    token.mint_raw(&alice, 10);

    assert_eq!(token.total_tracked(), 10i128.pow(7) + 10);
}

#[test]
fn mint_authorizes_the_sac_admin_with_no_global_auth_mocking() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();

    // No mock_all_auths / mock_auths anywhere: the double mocks the SAC
    // admin's authorization for minting on its own.
    token.mint_raw(&alice, 7);
    token.assert_balance(&alice, 7);
}

#[test]
fn token_operations_outside_mint_still_require_authorization() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    let bob = env.address();
    token.mint_raw(&alice, 100);

    // Only the admin's authorization for mint is mocked; an un-authorized
    // transfer must still be rejected by the host.
    env.assert_requires_auth(|| {
        TokenClient::new(env.env(), &token.address()).transfer(
            &alice,
            soroban_sdk::MuxedAddress::from(bob.clone()),
            &10,
        );
    });
}

#[test]
#[should_panic(expected = "token_with_decimals(9)")]
fn token_with_decimals_rejects_a_non_protocol_precision() {
    let env = TestEnv::new();
    let _ = env.token_with_decimals(9);
}

#[test]
fn decimal_scaling_overflow_is_prevented_with_actionable_error() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();

    // 1. Extreme amount with standard 7 decimals overflows i128
    let err = whole_to_base_units(i128::MAX, 7).expect_err("overflow should return Err");
    assert!(err.is_misuse());
    assert!(err.message().contains("overflows i128"));

    // 2. Excessively large decimal precision (e.g. 40) where 10^40 overflows i128
    let err_prec = whole_to_base_units(1, 40).expect_err("large precision should return Err");
    assert!(err_prec.is_misuse());
    assert!(err_prec
        .message()
        .contains("decimal precision 40 is too large"));

    let err_base =
        base_to_whole_units(1_000, 40).expect_err("large precision base should return Err");
    assert!(err_base.is_misuse());
    assert!(err_base
        .message()
        .contains("decimal precision 40 is too large"));

    // 3. TestToken methods use checked conversion
    let err_token = token
        .to_base_units(i128::MAX)
        .expect_err("token to_base_units overflow");
    assert!(err_token.is_misuse());

    // 4. TestToken::mint panics with Misuse instead of integer overflow
    let mint_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        token.mint(&alice, i128::MAX);
    }));
    assert!(mint_res.is_err(), "mint with overflow amount should panic");

    // 5. TestToken::assert_balance_whole panics with Misuse on overflow
    let assert_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        token.assert_balance_whole(&alice, i128::MAX);
    }));
    assert!(
        assert_res.is_err(),
        "assert_balance_whole with overflow amount should panic"
    );
}

#[test]
fn whole_unit_balance_conversion_and_assertions_work() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();

    token.mint(&alice, 15);
    token.assert_balance_whole(&alice, 15);
    assert_eq!(token.balance_whole(&alice), 15);
    token.assert_balance(&alice, 150_000_000);
}

#[test]
fn tracked_supply_remains_consistent_when_mint_traps() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();

    assert_eq!(token.total_tracked(), 0);

    // Negative mint via try_mint_raw should fail and keep total_tracked at 0
    let err_raw = token.try_mint_raw(&alice, -100);
    assert!(err_raw.is_err());
    assert_eq!(token.total_tracked(), 0);

    // Negative mint via try_mint should fail and keep total_tracked at 0
    let err_whole = token.try_mint(&alice, -5);
    assert!(err_whole.is_err());
    assert_eq!(token.total_tracked(), 0);

    // Negative mint via mint_raw trapped and caught with catch_unwind
    let trap_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        token.mint_raw(&alice, -500);
    }));
    assert!(trap_res.is_err());
    assert_eq!(token.total_tracked(), 0);

    // Successful mint increases total_tracked
    token.mint(&alice, 10);
    assert_eq!(token.total_tracked(), 100_000_000);

    // Subsequent trapped mint does not change total_tracked
    let _ = token.try_mint_raw(&alice, -1);
    assert_eq!(token.total_tracked(), 100_000_000);

    // Valid subsequent raw mint adds accurately
    token.mint_raw(&alice, 42);
    assert_eq!(token.total_tracked(), 100_000_042);
}

#[test]
fn integration_mint_many_table_fixtures_work() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    let bob = env.address();
    let carol = env.address();

    // Table of allocations with various types
    token.mint_many([(&alice, 10), (&bob, 25), (&carol, 50)]);
    token.assert_balance_whole(&alice, 10);
    token.assert_balance_whole(&bob, 25);
    token.assert_balance_whole(&carol, 50);

    token.mint_many_raw([(&alice, 5), (&bob, 15)]);
    token.assert_balance(&alice, 100_000_005);
    token.assert_balance(&bob, 250_000_015);
}

#[test]
fn integration_supply_and_balance_delta_assertions() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    let bob = env.address();

    // Supply delta around closure
    token.assert_supply_delta_whole(30, || {
        token.mint(&alice, 10);
        token.mint(&bob, 20);
    });

    // Balance delta around closure
    token.assert_balance_delta_whole(&alice, 5, || {
        token.mint(&alice, 5);
    });

    // Multi-account balance deltas
    token.assert_balances_delta_whole([(&alice, 1), (&bob, 2)], || {
        token.mint(&alice, 1);
        token.mint(&bob, 2);
    });
}

#[test]
fn integration_token_snapshot_and_diff() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    let bob = env.address();

    let before = token.snapshot(&alice);
    token.mint_many([(&alice, 7), (&bob, 3)]);
    let after = token.snapshot(&alice);

    let diff = before.diff(&after);
    diff.assert_balance_delta_whole(7);
    diff.assert_supply_delta_whole(10);
    assert_eq!(diff.balance_delta_whole().unwrap(), 7);
    assert_eq!(diff.supply_delta_whole().unwrap(), 10);
}

// ── Exact whole-unit balances (#138) ─────────────────────────────────────────

#[test]
fn exact_whole_unit_balance_accepts_round_balances_and_refuses_fractions() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();

    token.mint(&alice, 12);
    assert_eq!(token.balance_whole_exact(&alice), 12);

    // One stray base unit: the truncating query hides it, the exact one does not.
    token.mint_raw(&alice, 1);
    assert_eq!(token.balance_whole(&alice), 12);
    let message = token
        .try_balance_whole_exact(&alice)
        .unwrap_err()
        .to_string();
    assert!(message.contains("120000001 base units"), "{message}");
    assert!(message.contains("1 base units left over"), "{message}");
}

#[test]
fn exact_conversion_round_trips_with_whole_to_base() {
    for whole in [0, 1, 7, 1_000_000, -3] {
        let base = whole_to_base_units(whole, 7).unwrap();
        assert_eq!(base_to_whole_units_exact(base, 7).unwrap(), whole);
    }
    assert!(base_to_whole_units_exact(1, 7).is_err());
}

// ── Token metadata (#139) ────────────────────────────────────────────────────

#[test]
fn metadata_labels_a_token_and_formats_amounts_for_failure_messages() {
    let env = TestEnv::new();
    let token = env.token_with_metadata("US Dollar Coin", "USDC");
    let alice = env.address();
    token.mint_raw(&alice, 25_000_000);

    assert_eq!(token.metadata().name(), "US Dollar Coin");
    assert_eq!(token.format_amount(token.balance(&alice)), "2.5 USDC");
    assert!(TokenMetadata::new("US Dollar Coin", "US-DOLLAR").is_err());
}

// ── Tracked-holder enumeration (#141) ────────────────────────────────────────

#[test]
fn tracked_holders_cover_exactly_the_funded_addresses() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    let bob = env.address();
    let stranger = env.address();

    token.mint(&alice, 3);
    token.mint_raw(&bob, 4);

    assert_eq!(token.tracked_holders(), vec![alice.clone(), bob.clone()]);
    assert!(!token.is_tracked_holder(&stranger));

    let total: i128 = token
        .tracked_balances()
        .iter()
        .map(|(_, balance)| balance)
        .sum();
    assert_eq!(total, token.total_tracked());
}

// ── Multiple token assets (#140) ─────────────────────────────────────────────

#[test]
fn token_set_funds_several_assets_and_asserts_them_together() {
    let env = TestEnv::new();
    let tokens = env.token_set(["USDC", "EURC"]);
    let alice = env.address();

    tokens.mint_each(&alice, 10);
    tokens.token("EURC").mint_raw(&alice, 5);

    tokens.assert_balances(&alice, [("USDC", 100_000_000), ("EURC", 100_000_005)]);
    assert_eq!(tokens.token("USDC").tracked_holders(), vec![alice]);
}

 fix/tokens-717-718-719-720
// ---------------------------------------------------------------------------
// #717: transfer-only recipients are not tracked holders; snapshots show them.
// ---------------------------------------------------------------------------

#[test]
fn transfer_recipient_is_not_a_tracked_holder_but_appears_in_an_explicit_snapshot() {

 fix/tokens-batch-and-diff-guards
#[test]
fn batch_mint_overflow_is_rejected_before_any_mint() {
 main
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    let bob = env.address();

 fix/tokens-717-718-719-720
    token.mint_raw(&alice, 100);
    let before = token.snapshot_accounts([&alice, &bob]);

    env.env().mock_all_auths_allowing_non_root_auth();
    token.transfer(&alice, &bob, 100);
    let after = token.snapshot_accounts([&alice, &bob]);

    // Membership follows minting, not transfers.
    assert!(token.is_tracked_holder(&alice));
    assert!(!token.is_tracked_holder(&bob));
    assert_eq!(token.tracked_holders(), vec![alice.clone()]);

    // Live balances reflect the transfer.
    token.assert_balance(&alice, 0);
    token.assert_balance(&bob, 100);

    // The explicit snapshot covers both accounts and shows their deltas.
    let diff = before.diff(&after);
    assert_eq!(diff.balance_delta_of(&alice), Some(-100));
    assert_eq!(diff.balance_delta_of(&bob), Some(100));
    assert_eq!(diff.supply_delta(), 0);
}

// ---------------------------------------------------------------------------
// #718: batch mint errors name the failing allocation index.
// ---------------------------------------------------------------------------

#[test]
fn raw_batch_mint_with_negative_amount_in_a_later_repeated_row_names_its_index_and_mints_nothing() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    let bob = env.address();

    // Alice appears twice; the negative amount is in row 2.
    let result = token.try_mint_many_raw([(&alice, 10), (&bob, 20), (&alice, -5)]);
    let Err(err) = result else {
        panic!("a negative amount in any row must be rejected");
    };

    assert!(err.is_misuse(), "category must stay Misuse, got {err}");
    assert!(err.to_string().contains("allocation 2"), "message was: {err}");
    // Validation runs before any mint, so nothing moved.
    assert_eq!(token.total_tracked(), 0);
    assert_eq!(token.balance(&alice), 0);
    assert_eq!(token.balance(&bob), 0);
}

#[test]
fn whole_unit_batch_mint_conversion_overflow_names_its_index_and_stays_misuse() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    let bob = env.address();

    let result = token.try_mint_many([(&alice, 1), (&bob, i128::MAX)]);
    let Err(err) = result else {
        panic!("a whole-unit amount that overflows base units must be rejected");
    };

    assert!(err.is_misuse(), "category must stay Misuse, got {err}");
    assert!(err.to_string().contains("allocation 1"), "message was: {err}");
    assert!(err.to_string().contains("overflows i128"), "message was: {err}");
}

#[test]
fn raw_batch_mint_supply_overflow_on_a_later_row_keeps_misuse_and_names_the_row() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    let bob = env.address();

    let result = token.try_mint_many_raw([(&alice, i128::MAX), (&bob, 1)]);
    let Err(err) = result else {
        panic!("minting past i128::MAX of tracked supply must be rejected");
    };

    assert!(err.is_misuse(), "category must stay Misuse, got {err}");
    assert!(err.to_string().contains("allocation 1"), "message was: {err}");
}

// ---------------------------------------------------------------------------
// #719: delegated transfers draw on the allowance.
// ---------------------------------------------------------------------------

#[test]
fn transfer_from_moves_balances_and_leaves_the_remaining_allowance_after_a_partial_spend() {
    let env = TestEnv::new();
    let token = env.token();
    let owner = env.address();
    let spender = env.address();
    let recipient = env.address();

    token.mint_raw(&owner, 100);
    env.env().mock_all_auths_allowing_non_root_auth();
    token.approve(&owner, &spender, 60, 1_000);

    let before = token.snapshot_accounts([&owner, &recipient]);
    token.transfer_from(&spender, &owner, &recipient, 25);
    let after = token.snapshot_accounts([&owner, &recipient]);

    let diff = before.diff(&after);
    assert_eq!(diff.balance_delta_of(&owner), Some(-25));
    assert_eq!(diff.balance_delta_of(&recipient), Some(25));
    assert_eq!(token.allowance(&owner, &spender), 35);
    assert_eq!(diff.supply_delta(), 0);
}

#[test]
fn transfer_from_over_the_allowance_leaves_balances_and_allowance_unchanged() {
    let env = TestEnv::new();
    let token = env.token();
    let owner = env.address();
    let spender = env.address();
    let recipient = env.address();

    token.mint_raw(&owner, 100);
    env.env().mock_all_auths_allowing_non_root_auth();
    token.approve(&owner, &spender, 60, 1_000);

    let owner_before = token.balance(&owner);
    let recipient_before = token.balance(&recipient);
    let allowance_before = token.allowance(&owner, &spender);

    // One unit more than the allowance.
    assert!(token.try_transfer_from(&spender, &owner, &recipient, 61).is_err());

    assert_eq!(token.balance(&owner), owner_before);
    assert_eq!(token.balance(&recipient), recipient_before);
    assert_eq!(token.allowance(&owner, &spender), allowance_before);
}

// ---------------------------------------------------------------------------
// #720: delegated burns against an approved allowance.
// ---------------------------------------------------------------------------

#[test]
fn burn_from_reduces_balance_and_allowance_and_keeps_cumulative_mint_tracking() {
    let env = TestEnv::new();
    let token = env.token();
    let owner = env.address();
    let spender = env.address();

    token.mint_raw(&owner, 100);
    env.env().mock_all_auths_allowing_non_root_auth();
    token.approve(&owner, &spender, 60, 1_000);

    token.burn_from(&spender, &owner, 30);

    token.assert_balance(&owner, 70);
    token.assert_allowance(&owner, &spender, 30);
    // Burns do not change what was minted.
    assert_eq!(token.total_tracked(), 100);
}

#[test]
fn burn_from_beyond_the_allowance_is_rejected_and_changes_nothing() {
    let env = TestEnv::new();
    let token = env.token();
    let owner = env.address();
    let spender = env.address();

    token.mint_raw(&owner, 100);
    env.env().mock_all_auths_allowing_non_root_auth();
    token.approve(&owner, &spender, 60, 1_000);

    assert!(token.try_burn_from(&spender, &owner, 61).is_err());

    token.assert_balance(&owner, 100);
    token.assert_allowance(&owner, &spender, 60);
    assert_eq!(token.total_tracked(), 100);
}

#[test]
fn burn_from_without_spender_authorization_is_rejected_by_the_host() {
    let env = TestEnv::new();
    let token = env.token();
    let owner = env.address();
    let spender = env.address();
    token.mint_raw(&owner, 100);

    // No authorization is mocked for the spender, so the host must reject it.
    env.assert_requires_auth(|| {
        token.burn_from(&spender, &owner, 10);
    });

    // Nonzero starting total, so the preflight compares against a real base.
    token.mint_raw(&alice, 1);
    let total_before = token.total_tracked();
    let holders_before = token.tracked_holders();

    // Each amount fits alone; the cumulative sum with the existing total does not.
    let result = token.try_mint_many_raw([(&bob, i128::MAX), (&alice, 1)]);

    assert!(result.is_err());
    assert_eq!(token.total_tracked(), total_before);
    assert_eq!(token.tracked_holders(), holders_before);
    assert_eq!(token.balance(&bob), 0);
    assert_eq!(token.balance(&alice), 1);
}

#[test]
fn diff_of_overlapping_account_sets_pins_missing_observations() {
    let env = TestEnv::new();
    let token = env.token();
    let a = env.address();
    let b = env.address();
    let c = env.address();

    token.mint_raw(&b, 5);
    let before = token.snapshot_accounts([&a, &b]);
    token.mint_raw(&b, 3);
    token.mint_raw(&c, 9);
    let after = token.snapshot_accounts([&b, &c]);

    let diff = before.diff(&after);
    // Observed only before: no delta, not a delta of zero.
    assert_eq!(diff.balance_delta_of(&a), None);
    // Observed in both: the real change.
    assert_eq!(diff.balance_delta_of(&b), Some(3));
    // Observed only after: no delta, not a delta of zero.
    assert_eq!(diff.balance_delta_of(&c), None);
}

#[test]
fn diff_records_an_unchanged_account_as_zero_not_missing() {
    let env = TestEnv::new();
    let token = env.token();
    let a = env.address();
    token.mint_raw(&a, 4);

    let before = token.snapshot_accounts([&a]);
    let after = token.snapshot_accounts([&a]);

    assert_eq!(before.diff(&after).balance_delta_of(&a), Some(0));
}

#[test]
fn conflicting_balance_expectations_fail_before_the_closure_runs() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    let runs = Cell::new(0);

    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        token.assert_balances_delta([(&alice, 100), (&alice, 200)], || {
            runs.set(runs.get() + 1);
        });
    }));

    assert!(result.is_err());
    assert_eq!(runs.get(), 0);
}

#[test]
fn conflicting_whole_unit_expectations_fail_before_the_closure_runs() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    let runs = Cell::new(0);

    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        token.assert_balances_delta_whole([(&alice, 1), (&alice, 2)], || {
            runs.set(runs.get() + 1);
        });
    }));

    assert!(result.is_err());
    assert_eq!(runs.get(), 0);
}

#[test]
fn identical_duplicate_balance_expectations_are_accepted() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();

    token.assert_balances_delta([(&alice, 100), (&alice, 100)], || {
        token.mint_raw(&alice, 100);
    });

    assert_eq!(token.balance(&alice), 100);
}

#[test]
fn revoking_one_allowance_leaves_the_other_intact() {
    let env = TestEnv::new();
    let token = env.token();
    let owner = env.address();
    let first = env.address();
    let second = env.address();

    token.mint_raw(&owner, 500);
    token.approve(&owner, &first, 50, 1_000);
    token.approve(&owner, &second, 70, 1_000);
    let owner_balance = token.balance(&owner);

    token.approve(&owner, &first, 0, 1_000);
    assert_eq!(token.allowance(&owner, &first), 0);
    assert_eq!(token.allowance(&owner, &second), 70);
    assert_eq!(token.balance(&owner), owner_balance);
    assert_eq!(token.balance(&first), 0);
    assert_eq!(token.balance(&second), 0);

    // Repeating the revocation must not touch the remaining approval.
    token.approve(&owner, &first, 0, 1_000);
    assert_eq!(token.allowance(&owner, &first), 0);
    assert_eq!(token.allowance(&owner, &second), 70);
    assert_eq!(token.balance(&owner), owner_balance);

 fix/issues-708-709-710-712
// ── #712: primary whole-balance accessors return misuse errors, never panic ──

#[test]
fn supply_snapshot_whole_balance_is_misuse_error() {
    let env = TestEnv::new();
    let token = env.token();
    token.mint(&env.address(), 5);
    let snap = token.snapshot_supply();
    assert!(matches!(
        snap.balance_whole(),
        Err(soroban_testkit::core::TestkitError::Misuse(_))
    ));
}

#[test]
fn supply_diff_whole_balance_is_misuse_error() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    let before = token.snapshot_supply();
    token.mint(&alice, 3);
    let diff = before.diff(&token.snapshot_supply());
    assert!(matches!(
        diff.balance_delta_whole(),
        Err(soroban_testkit::core::TestkitError::Misuse(_))
    ));
}

#[test]
fn single_account_whole_balance_still_truncates() {
    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    token.mint(&alice, 10);
    let snap = token.snapshot(&alice);
    assert_eq!(snap.balance_whole().unwrap(), 10);

// ── #715: the allowance is live through live_until_ledger and zero after it ──

#[test]
fn allowance_is_live_at_live_until_ledger_and_zero_one_ledger_later() {
    use soroban_sdk::testutils::Ledger as _;

    let env = TestEnv::new();
    let token = env.token();
    let alice = env.address();
    let bob = env.address();
    let carol = env.address();
    token.mint_raw(&alice, 200);
    env.env().mock_all_auths_allowing_non_root_auth();

    let start = env.env().ledger().sequence();
    let live_until = start + 10;
    token.approve(&alice, &bob, 100, live_until);
    // A separate spender with a later expiration must keep its allowance across the boundary.
    token.approve(&alice, &carol, 50, live_until + 100);

    // Up to and including live_until_ledger the allowance is the approved amount.
    env.advance_ledgers(live_until - start);
    assert_eq!(env.env().ledger().sequence(), live_until);
    assert_eq!(token.allowance(&alice, &bob), 100, "final live reading at live_until_ledger");

    // The first ledger after the expiration reads zero.
    env.advance_ledgers(1);
    assert_eq!(token.allowance(&alice, &bob), 0, "first zero reading after live_until_ledger");

    // The later-expiring spender is unaffected.
    assert_eq!(token.allowance(&alice, &carol), 50);
 main
 main
 main
}
