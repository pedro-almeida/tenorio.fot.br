/*
[PT-BR]: Agendador simplificado e explicável estilo FSRS para revisão espaçada, escrito do zero e determinístico.
[EN-GB]: Simplified, explainable, deterministic FSRS-like spaced review scheduler written from scratch.
[AI-CTX]:
@llm-context: Pure scheduling logic at backend/src/study/scheduler.rs.
@llm-invariant: Zero copied third-party code; stability is clamped to [1.0, 3650.0] days and difficulty to [1.0, 10.0].
@llm-workflow: Computes next interval, updated stability/difficulty, due date, and a human-readable explanation for every review.
*/

use chrono::{Duration, NaiveDate};

use crate::study::models::ReviewOutcome;

pub const INITIAL_STABILITY_DAYS: f64 = 1.0;
pub const MIN_STABILITY_DAYS: f64 = 1.0;
pub const MAX_STABILITY_DAYS: f64 = 3650.0;
pub const INITIAL_DIFFICULTY: f64 = 5.0;
pub const MIN_DIFFICULTY: f64 = 1.0;
pub const MAX_DIFFICULTY: f64 = 10.0;

#[derive(Debug, Clone, Copy)]
pub struct ScheduleState {
    pub stability_days: f64,
    pub difficulty: f64,
    pub reps: i32,
    pub lapses: i32,
    pub last_interval_days: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleOutcome {
    pub stability_days: f64,
    pub difficulty: f64,
    pub reps: i32,
    pub lapses: i32,
    pub next_interval_days: i32,
    pub next_due_on: NaiveDate,
    pub explanation: String,
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

pub fn schedule_review(
    state: ScheduleState,
    outcome: ReviewOutcome,
    reviewed_on: NaiveDate,
) -> ScheduleOutcome {
    match outcome {
        ReviewOutcome::Correct => {
            let new_reps = state.reps + 1;
            let new_lapses = state.lapses;
            let new_difficulty =
                round2((state.difficulty - 0.35).clamp(MIN_DIFFICULTY, MAX_DIFFICULTY));
            let growth = round2(
                1.3 + ((MAX_DIFFICULTY - new_difficulty) / (MAX_DIFFICULTY - MIN_DIFFICULTY)) * 1.2,
            );

            let (new_stability, next_interval_days) = if state.reps == 0 {
                (INITIAL_STABILITY_DAYS, 1)
            } else if state.reps == 1 {
                let s = round2((state.stability_days * growth).clamp(2.0, MAX_STABILITY_DAYS));
                let interval = (s.round() as i32).clamp(2, 3650);
                (s, interval)
            } else {
                let s = round2(
                    (state.stability_days * growth).clamp(MIN_STABILITY_DAYS, MAX_STABILITY_DAYS),
                );
                let interval = (s.round() as i32)
                    .max(state.last_interval_days + 1)
                    .clamp(1, 3650);
                (s, interval)
            };

            let next_due_on = reviewed_on + Duration::days(i64::from(next_interval_days));
            let explanation = format!(
                "correct (rep #{new_reps}): difficulty {:.2} -> {new_difficulty:.2}, \
                 growth={growth:.2}x, stability {:.2}d -> {new_stability:.2}d, \
                 next interval={next_interval_days}d (due {next_due_on})",
                state.difficulty, state.stability_days
            );

            ScheduleOutcome {
                stability_days: new_stability,
                difficulty: new_difficulty,
                reps: new_reps,
                lapses: new_lapses,
                next_interval_days,
                next_due_on,
                explanation,
            }
        }
        ReviewOutcome::Incorrect => {
            let new_reps = 0;
            let new_lapses = state.lapses + 1;
            let new_difficulty =
                round2((state.difficulty + 0.75).clamp(MIN_DIFFICULTY, MAX_DIFFICULTY));
            let new_stability =
                round2((state.stability_days * 0.5).clamp(MIN_STABILITY_DAYS, MAX_STABILITY_DAYS));
            let next_interval_days = 1;
            let next_due_on = reviewed_on + Duration::days(1);
            let explanation = format!(
                "incorrect (lapse #{new_lapses}): streak reset, difficulty {:.2} -> {new_difficulty:.2}, \
                 stability {:.2}d -> {new_stability:.2}d, re-queued in {next_interval_days}d (due {next_due_on})",
                state.difficulty, state.stability_days
            );

            ScheduleOutcome {
                stability_days: new_stability,
                difficulty: new_difficulty,
                reps: new_reps,
                lapses: new_lapses,
                next_interval_days,
                next_due_on,
                explanation,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correct_reviews_expand_interval_and_lower_difficulty() {
        let day0 = NaiveDate::from_ymd_opt(2026, 4, 10).expect("valid date");
        let s1 = schedule_review(
            ScheduleState {
                stability_days: INITIAL_STABILITY_DAYS,
                difficulty: INITIAL_DIFFICULTY,
                reps: 0,
                lapses: 0,
                last_interval_days: 0,
            },
            ReviewOutcome::Correct,
            day0,
        );
        assert_eq!(s1.reps, 1);
        assert_eq!(s1.next_interval_days, 1);
        assert_eq!(
            s1.next_due_on,
            NaiveDate::from_ymd_opt(2026, 4, 11).unwrap()
        );
        assert!(s1.difficulty < INITIAL_DIFFICULTY);
        assert!(s1.explanation.contains("correct (rep #1)"));

        let s2 = schedule_review(
            ScheduleState {
                stability_days: s1.stability_days,
                difficulty: s1.difficulty,
                reps: s1.reps,
                lapses: s1.lapses,
                last_interval_days: s1.next_interval_days,
            },
            ReviewOutcome::Correct,
            s1.next_due_on,
        );
        assert_eq!(s2.reps, 2);
        assert!(s2.next_interval_days >= 2);
        assert!(s2.stability_days > s1.stability_days);

        let s3 = schedule_review(
            ScheduleState {
                stability_days: s2.stability_days,
                difficulty: s2.difficulty,
                reps: s2.reps,
                lapses: s2.lapses,
                last_interval_days: s2.next_interval_days,
            },
            ReviewOutcome::Correct,
            s2.next_due_on,
        );
        assert_eq!(s3.reps, 3);
        assert!(s3.next_interval_days > s2.next_interval_days);
        assert!(s3.difficulty < s2.difficulty);
    }

    #[test]
    fn incorrect_review_resets_streak_and_requeues_tomorrow() {
        let day = NaiveDate::from_ymd_opt(2026, 4, 15).expect("valid date");
        let outcome = schedule_review(
            ScheduleState {
                stability_days: 8.0,
                difficulty: 4.0,
                reps: 3,
                lapses: 0,
                last_interval_days: 8,
            },
            ReviewOutcome::Incorrect,
            day,
        );
        assert_eq!(outcome.reps, 0);
        assert_eq!(outcome.lapses, 1);
        assert_eq!(outcome.next_interval_days, 1);
        assert_eq!(outcome.stability_days, 4.0);
        assert_eq!(outcome.difficulty, 4.75);
        assert_eq!(
            outcome.next_due_on,
            NaiveDate::from_ymd_opt(2026, 4, 16).unwrap()
        );
        assert!(outcome.explanation.contains("incorrect (lapse #1)"));
    }

    #[test]
    fn parameters_are_clamped_to_valid_bounds() {
        let day = NaiveDate::from_ymd_opt(2026, 4, 20).expect("valid date");
        let hard = schedule_review(
            ScheduleState {
                stability_days: 1.0,
                difficulty: MAX_DIFFICULTY,
                reps: 2,
                lapses: 1,
                last_interval_days: 1,
            },
            ReviewOutcome::Incorrect,
            day,
        );
        assert_eq!(hard.difficulty, MAX_DIFFICULTY);
        assert_eq!(hard.stability_days, MIN_STABILITY_DAYS);

        let easy = schedule_review(
            ScheduleState {
                stability_days: MAX_STABILITY_DAYS,
                difficulty: MIN_DIFFICULTY,
                reps: 10,
                lapses: 0,
                last_interval_days: 3000,
            },
            ReviewOutcome::Correct,
            day,
        );
        assert_eq!(easy.difficulty, MIN_DIFFICULTY);
        assert_eq!(easy.stability_days, MAX_STABILITY_DAYS);
        assert_eq!(easy.next_interval_days, 3650);
    }
}
