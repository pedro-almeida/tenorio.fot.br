/*
[PT-BR]: Política pura de polling adaptativo (5/30/120 min), backoff de erro, limite de lote 5 e agendador em memória para confirmação ativa de contratos Autentique.
[EN-GB]: Pure adaptive polling policy (5/30/120 min), error backoff, batch limit 5, and in-memory scheduler for active Autentique contract confirmation.
[AI-CTX]:
@llm-context: Adaptive polling scheduler module at backend/src/public_booking/autentique_polling.rs (issue #134).
@llm-invariant: Intervals strictly 5 min (recent), 30 min (intermediate), 120 min (old); max batch 5; max 1 in-flight check enforced by caller semaphore; zero tight loops on error.
@llm-security: Stores only booking UUIDs, timestamps, and attempt/error counters — zero PII, zero tokens, zero webhook payloads.
*/

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

pub const AUTENTIQUE_POLL_MAX_BATCH_SIZE: usize = 5;
pub const AUTENTIQUE_POLL_MAX_IN_FLIGHT: usize = 1;

pub const POLL_INTERVAL_RECENT_SECS: i64 = 5 * 60; // 5 min
pub const POLL_INTERVAL_INTERMEDIATE_SECS: i64 = 30 * 60; // 30 min
pub const POLL_INTERVAL_OLD_SECS: i64 = 120 * 60; // 120 min

pub const AGE_RECENT_THRESHOLD_MINUTES: i64 = 30;
pub const AGE_INTERMEDIATE_THRESHOLD_HOURS: i64 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutentiquePollReport {
    pub disabled: bool,
    pub skipped_in_flight: bool,
    pub candidates_found: usize,
    pub checked_count: usize,
    pub transitioned_count: usize,
    pub pending_count: usize,
    pub inconclusive_count: usize,
    pub error_count: usize,
    pub signature_link_backfill_error_count: usize,
    pub polled_at: DateTime<Utc>,
}

impl AutentiquePollReport {
    pub fn disabled(now: DateTime<Utc>) -> Self {
        Self {
            disabled: true,
            skipped_in_flight: false,
            candidates_found: 0,
            checked_count: 0,
            transitioned_count: 0,
            pending_count: 0,
            inconclusive_count: 0,
            error_count: 0,
            signature_link_backfill_error_count: 0,
            polled_at: now,
        }
    }

    pub fn skipped_in_flight(now: DateTime<Utc>) -> Self {
        Self {
            disabled: false,
            skipped_in_flight: true,
            candidates_found: 0,
            checked_count: 0,
            transitioned_count: 0,
            pending_count: 0,
            inconclusive_count: 0,
            error_count: 0,
            signature_link_backfill_error_count: 0,
            polled_at: now,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PollScheduleEntry {
    pub first_seen_at: DateTime<Utc>,
    pub next_check_at: DateTime<Utc>,
    pub attempts: u32,
    pub consecutive_errors: u32,
}

/// Computes the adaptive base interval from contract age.
/// - `< 30 min`: 5 min
/// - `30 min .. < 4 h`: 30 min
/// - `>= 4 h`: 120 min
pub fn adaptive_base_interval_secs(first_seen_at: DateTime<Utc>, now: DateTime<Utc>) -> i64 {
    let age = now.signed_duration_since(first_seen_at);
    if age < Duration::minutes(AGE_RECENT_THRESHOLD_MINUTES) {
        POLL_INTERVAL_RECENT_SECS
    } else if age < Duration::hours(AGE_INTERMEDIATE_THRESHOLD_HOURS) {
        POLL_INTERVAL_INTERMEDIATE_SECS
    } else {
        POLL_INTERVAL_OLD_SECS
    }
}

/// Computes the next polling interval, adding exponential backoff on consecutive errors
/// (capped at 120 min) so failed or inconclusive checks never form a tight loop.
pub fn compute_next_interval_secs(
    first_seen_at: DateTime<Utc>,
    now: DateTime<Utc>,
    consecutive_errors: u32,
) -> i64 {
    let base = adaptive_base_interval_secs(first_seen_at, now);
    if consecutive_errors == 0 {
        return base;
    }
    let shift = consecutive_errors.saturating_sub(1).min(5);
    let backoff = POLL_INTERVAL_RECENT_SECS.saturating_mul(1i64 << shift);
    base.max(backoff).min(POLL_INTERVAL_OLD_SECS)
}

#[derive(Debug, Default)]
pub struct AdaptivePollScheduler {
    entries: HashMap<Uuid, PollScheduleEntry>,
}

impl AdaptivePollScheduler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn entry(&self, booking_id: Uuid) -> Option<&PollScheduleEntry> {
        self.entries.get(&booking_id)
    }

    /// Returns `true` if the booking is eligible to be checked at `now`.
    /// Unknown bookings default to due immediately, anchored at `fallback_anchor`.
    pub fn is_due(&self, booking_id: Uuid, now: DateTime<Utc>) -> bool {
        match self.entries.get(&booking_id) {
            Some(entry) => entry.next_check_at <= now,
            None => true,
        }
    }

    /// Accelerates the next check for a booking (called when a valid webhook wakes it up).
    /// Respects existing `first_seen_at` and resets `next_check_at` to `now`.
    pub fn schedule_immediate(
        &mut self,
        booking_id: Uuid,
        fallback_anchor: DateTime<Utc>,
        now: DateTime<Utc>,
    ) {
        let entry = self
            .entries
            .entry(booking_id)
            .or_insert_with(|| PollScheduleEntry {
                first_seen_at: fallback_anchor.min(now),
                next_check_at: now,
                attempts: 0,
                consecutive_errors: 0,
            });
        entry.next_check_at = now;
    }

    /// Records a non-error pending check and returns the scheduled interval in seconds.
    pub fn record_pending(
        &mut self,
        booking_id: Uuid,
        fallback_anchor: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> i64 {
        let entry = self
            .entries
            .entry(booking_id)
            .or_insert_with(|| PollScheduleEntry {
                first_seen_at: fallback_anchor.min(now),
                next_check_at: now,
                attempts: 0,
                consecutive_errors: 0,
            });
        entry.attempts = entry.attempts.saturating_add(1);
        entry.consecutive_errors = 0;
        let interval = compute_next_interval_secs(entry.first_seen_at, now, 0);
        entry.next_check_at = now + Duration::seconds(interval);
        interval
    }

    /// Records an API error, timeout, or inconclusive response with backoff and returns the interval in seconds.
    pub fn record_error_or_inconclusive(
        &mut self,
        booking_id: Uuid,
        fallback_anchor: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> i64 {
        let entry = self
            .entries
            .entry(booking_id)
            .or_insert_with(|| PollScheduleEntry {
                first_seen_at: fallback_anchor.min(now),
                next_check_at: now,
                attempts: 0,
                consecutive_errors: 0,
            });
        entry.attempts = entry.attempts.saturating_add(1);
        entry.consecutive_errors = entry.consecutive_errors.saturating_add(1);
        let interval =
            compute_next_interval_secs(entry.first_seen_at, now, entry.consecutive_errors);
        entry.next_check_at = now + Duration::seconds(interval);
        interval
    }

    /// Removes a booking once it reaches a terminal contract status (signed/refused/expired).
    pub fn remove(&mut self, booking_id: Uuid) {
        self.entries.remove(&booking_id);
    }

    /// Selects up to `max_batch` due booking IDs ordered by `next_check_at` (oldest first).
    pub fn select_due_batch(
        &self,
        candidates: &[(Uuid, DateTime<Utc>)],
        now: DateTime<Utc>,
        max_batch: usize,
    ) -> Vec<Uuid> {
        let mut due: Vec<(DateTime<Utc>, Uuid)> = candidates
            .iter()
            .filter_map(|(id, fallback_anchor)| {
                let next_at = self
                    .entries
                    .get(id)
                    .map(|e| e.next_check_at)
                    .unwrap_or(*fallback_anchor);
                if self.is_due(*id, now) {
                    Some((next_at, *id))
                } else {
                    None
                }
            })
            .collect();
        due.sort_by_key(|(next_at, id)| (*next_at, *id));
        due.into_iter().take(max_batch).map(|(_, id)| id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_intervals_follow_5_30_120_policy() {
        let anchor = DateTime::parse_from_rfc3339("2026-12-31T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        // Recent: < 30 min -> 5 min
        assert_eq!(
            adaptive_base_interval_secs(anchor, anchor),
            POLL_INTERVAL_RECENT_SECS
        );
        assert_eq!(
            adaptive_base_interval_secs(anchor, anchor + Duration::minutes(29)),
            POLL_INTERVAL_RECENT_SECS
        );
        // Intermediate: 30 min .. < 4 h -> 30 min
        assert_eq!(
            adaptive_base_interval_secs(anchor, anchor + Duration::minutes(30)),
            POLL_INTERVAL_INTERMEDIATE_SECS
        );
        assert_eq!(
            adaptive_base_interval_secs(anchor, anchor + Duration::minutes(239)),
            POLL_INTERVAL_INTERMEDIATE_SECS
        );
        // Old: >= 4 h -> 120 min
        assert_eq!(
            adaptive_base_interval_secs(anchor, anchor + Duration::hours(4)),
            POLL_INTERVAL_OLD_SECS
        );
        assert_eq!(
            adaptive_base_interval_secs(anchor, anchor + Duration::hours(24)),
            POLL_INTERVAL_OLD_SECS
        );
    }

    #[test]
    fn error_backoff_prevents_tight_loop_and_caps_at_120_min() {
        let anchor = DateTime::parse_from_rfc3339("2026-12-31T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(compute_next_interval_secs(anchor, anchor, 1), 5 * 60);
        assert_eq!(compute_next_interval_secs(anchor, anchor, 2), 10 * 60);
        assert_eq!(compute_next_interval_secs(anchor, anchor, 3), 20 * 60);
        assert_eq!(compute_next_interval_secs(anchor, anchor, 4), 40 * 60);
        assert_eq!(compute_next_interval_secs(anchor, anchor, 5), 80 * 60);
        assert_eq!(compute_next_interval_secs(anchor, anchor, 6), 120 * 60);
        assert_eq!(compute_next_interval_secs(anchor, anchor, 99), 120 * 60);

        // When base interval is already 30 min, 1 error does not drop below 30 min.
        assert_eq!(
            compute_next_interval_secs(anchor, anchor + Duration::minutes(45), 1),
            30 * 60
        );
    }
}
