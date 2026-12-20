//! TTL observation, renewal and bound helpers (issues #704–#707).
//!
//! These sit beside the expiry simulation in [`super::expiry`] and reuse its
//! reads. Nothing here advances the ledger, so every helper observes the entry
//! at the sequence the caller is already at.

use std::fmt;

use soroban_sdk::{Address, Env, IntoVal, Val};

use super::expiry::{StorageKind, TtlTimeline};
use crate::core::{TestEnv, TestkitError};

// ─── #706: checked observation around a closure ──────────────────────────────

/// Which read an observation failed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservePhase {
    /// The initial read, before the closure ran.
    Before,
    /// The final read, after the closure ran.
    After,
}

/// A failed TTL read during [`observe_ttl`], with the phase it happened in.
#[derive(Debug)]
pub struct TtlObserveError {
    pub phase: ObservePhase,
    pub source: TestkitError,
}

impl fmt::Display for TtlObserveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let phase = match self.phase {
            ObservePhase::Before => "before the closure ran",
            ObservePhase::After => "after the closure ran",
        };
        write!(f, "TTL read failed {phase}: {}", self.source)
    }
}

/// The closure's result and the entry's TTL on either side of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TtlObservation<T> {
    pub value: T,
    pub before: u32,
    pub after: u32,
}

/// Run `f` once and return its result with the entry's TTL before and after.
///
/// If the initial read fails, `f` is not called. If the final read fails, the
/// error says so, and the closure's result is dropped.
pub fn observe_ttl<K, T>(
    env: &TestEnv,
    contract: &Address,
    kind: StorageKind,
    key: K,
    f: impl FnOnce() -> T,
) -> Result<TtlObservation<T>, TtlObserveError>
where
    K: IntoVal<Env, Val> + Clone,
{
    let before = env
        .try_ttl_of(contract, kind, key.clone())
        .map_err(|source| TtlObserveError {
            phase: ObservePhase::Before,
            source,
        })?;
    let value = f();
    let after = env
        .try_ttl_of(contract, kind, key)
        .map_err(|source| TtlObserveError {
            phase: ObservePhase::After,
            source,
        })?;
    Ok(TtlObservation {
        value,
        before,
        after,
    })
}

// ─── #707: idempotent renewal ─────────────────────────────────────────────────

/// Why [`assert_idempotent_renewal`] failed.
#[derive(Debug)]
pub enum IdempotentRenewalError {
    /// The first renewal did not extend the TTL.
    FirstCallDidNotExtend { before: u32, after: u32 },
    /// The immediate second renewal, at the same ledger, moved the deadline.
    SecondCallChangedDeadline { after_first: u32, after_second: u32 },
    /// A TTL read failed.
    Read(TtlObserveError),
}

impl fmt::Display for IdempotentRenewalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FirstCallDidNotExtend { before, after } => write!(
                f,
                "the first renewal did not extend the TTL (before {before}, after {after})"
            ),
            Self::SecondCallChangedDeadline {
                after_first,
                after_second,
            } => write!(
                f,
                "the second renewal at the same ledger moved the deadline (after first {after_first}, after second {after_second})"
            ),
            Self::Read(err) => write!(f, "{err}"),
        }
    }
}

/// Check that `renew` extends the entry's TTL once, and that calling it again
/// at the same ledger leaves the renewed deadline where it is.
///
/// Reports which call broke the policy: the first must extend, the second
/// must be a no-op.
pub fn assert_idempotent_renewal<K>(
    env: &TestEnv,
    contract: &Address,
    kind: StorageKind,
    key: K,
    mut renew: impl FnMut(),
) -> Result<(), IdempotentRenewalError>
where
    K: IntoVal<Env, Val> + Clone,
{
    let read = |phase: ObservePhase, key: K| {
        env.try_ttl_of(contract, kind, key)
            .map_err(|source| IdempotentRenewalError::Read(TtlObserveError { phase, source }))
    };

    let before = read(ObservePhase::Before, key.clone())?;
    renew();
    let after_first = read(ObservePhase::After, key.clone())?;
    if after_first <= before {
        return Err(IdempotentRenewalError::FirstCallDidNotExtend {
            before,
            after: after_first,
        });
    }

    renew();
    let after_second = read(ObservePhase::After, key)?;
    if after_second != after_first {
        return Err(IdempotentRenewalError::SecondCallChangedDeadline {
            after_first,
            after_second,
        });
    }
    Ok(())
}

// ─── #705: renewal order ──────────────────────────────────────────────────────

/// One entry in a renewal plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenewalPlan<'a> {
    pub label: &'a str,
    pub timeline: TtlTimeline,
    /// The ledger by which this entry should be renewed: its expiry minus the
    /// requested lead time, floored at 0.
    pub renew_by_sequence: u32,
    /// Whether the renewal point has already been reached.
    pub due: bool,
}

/// Order labelled timelines by when they need renewing, earliest first.
///
/// Entries are sorted by their renewal sequence, then by absolute expiry. Entries
/// that tie on both keep their input order, so the plan is deterministic for a
/// given input. Entries already due sort first, and the subtraction cannot
/// underflow.
pub fn plan_renewals<'a>(
    entries: &[(&'a str, TtlTimeline)],
    lead_ledgers: u32,
) -> Vec<RenewalPlan<'a>> {
    let mut plans: Vec<RenewalPlan<'a>> = entries
        .iter()
        .map(|(label, timeline)| {
            let renew_by = timeline.expires_at_sequence.saturating_sub(lead_ledgers);
            RenewalPlan {
                label,
                timeline: *timeline,
                renew_by_sequence: renew_by,
                due: timeline.current_sequence >= renew_by,
            }
        })
        .collect();
    plans.sort_by_key(|plan| (plan.renew_by_sequence, plan.timeline.expires_at_sequence));
    plans
}

// ─── #704: inclusive TTL bounds ───────────────────────────────────────────────

/// Why [`assert_ttl_within`] failed.
#[derive(Debug)]
pub enum TtlBoundError {
    /// `min` is greater than `max`. Reported before any read, so it is never
    /// confused with a missing key.
    InvertedBounds { min: u32, max: u32 },
    /// The entry does not exist, so it has no TTL to check.
    Missing(TestkitError),
    /// The TTL is outside the inclusive range.
    OutOfRange { ttl: u32, min: u32, max: u32 },
}

impl fmt::Display for TtlBoundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvertedBounds { min, max } => {
                write!(f, "TTL bounds are inverted: min {min} is greater than max {max}")
            }
            Self::Missing(err) => write!(f, "no TTL to check: {err}"),
            Self::OutOfRange { ttl, min, max } => {
                write!(f, "TTL {ttl} is outside the inclusive range {min}..={max}")
            }
        }
    }
}

/// Assert the entry's TTL lies within `min..=max` ledgers, endpoints included.
pub fn assert_ttl_within<K>(
    env: &TestEnv,
    contract: &Address,
    kind: StorageKind,
    key: K,
    min: u32,
    max: u32,
) -> Result<(), TtlBoundError>
where
    K: IntoVal<Env, Val>,
{
    if min > max {
        return Err(TtlBoundError::InvertedBounds { min, max });
    }
    let ttl = env
        .try_ttl_of(contract, kind, key)
        .map_err(TtlBoundError::Missing)?;
    if ttl < min || ttl > max {
        return Err(TtlBoundError::OutOfRange { ttl, min, max });
    }
    Ok(())
}
