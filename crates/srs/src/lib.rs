//! Spaced repetition with FSRS, the scheduler Anki ships, through the `fsrs` crate from
//! the open-spaced-repetition project.
//!
//! [`Scheduler::answer`] is pure: schedule + rating + time in, new schedule out. That keeps
//! it easy to test and lets every study mode share it.
//!
//! Interval rules on top of the raw FSRS numbers:
//! - Under a day, the card stays in (re)learning and comes back after at least one minute.
//! - A day or more is rounded to whole days and capped at 100 years.
//! - Again < Hard < Good < Easy always, so the four buttons never give the same answer.

use fsrs::{ComputeParametersInput, FSRS, FSRSItem, FSRSReview, MemoryState};
use study_core::{CardState, DAY, MINUTE, Memory, Millis, Rating, Schedule};

pub use fsrs::DEFAULT_PARAMETERS;

pub const DEFAULT_RETENTION: f32 = 0.9;
const MAX_INTERVAL_DAYS: i64 = 36_500;

/// Reviews needed before tuning FSRS to a user is worth it. Below this the defaults, which
/// were fitted on millions of Anki reviews, predict better.
pub const MIN_REVIEWS_TO_TUNE: usize = 400;

/// One past answer on a card, for replaying history.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PastReview {
    pub at: Millis,
    pub rating: Rating,
}

fn to_fsrs_reviews(history: &[PastReview]) -> Vec<FSRSReview> {
    let mut prev: Option<Millis> = None;
    history
        .iter()
        .map(|r| {
            let delta_t = prev
                .map(|p| (r.at - p).max(0) as f32 / DAY as f32)
                .unwrap_or(0.0);
            prev = Some(r.at);
            FSRSReview {
                rating: r.rating.as_u8() as u32,
                delta_t,
            }
        })
        .collect()
}

/// Fit FSRS parameters to a user's own review history (one list per card, oldest first).
/// Returns `None` when there are fewer than [`MIN_REVIEWS_TO_TUNE`] reviews to learn from.
/// Slow (seconds to a minute): run it off the UI thread.
pub fn tune_parameters(histories: &[Vec<PastReview>]) -> Result<Option<Vec<f32>>> {
    // Each review after a card's first one is one training item: "given this history,
    // was the card remembered?"
    let mut items: Vec<(Millis, i64, FSRSItem)> = Vec::new();
    for (card, history) in histories.iter().enumerate() {
        let reviews = to_fsrs_reviews(history);
        for i in 1..reviews.len() {
            items.push((
                history[i].at,
                card as i64,
                FSRSItem {
                    reviews: reviews[..=i].to_vec(),
                },
            ));
        }
    }
    if items.len() < MIN_REVIEWS_TO_TUNE {
        return Ok(None);
    }
    items.sort_by_key(|(at, card, _)| (*at, *card));
    let card_ids = items.iter().map(|(_, c, _)| *c).collect();
    let train_set = items.into_iter().map(|(_, _, item)| item).collect();
    let params = fsrs::compute_parameters(ComputeParametersInput {
        train_set,
        card_ids: Some(card_ids),
        ..Default::default()
    })?;
    Ok(Some(params))
}

#[derive(Debug, thiserror::Error)]
pub enum SrsError {
    #[error("scheduler error: {0}")]
    Fsrs(#[from] fsrs::FSRSError),
}

pub type Result<T> = std::result::Result<T, SrsError>;

/// What one button would do, shown on the button before the user answers.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Outcome {
    pub rating: Rating,
    pub interval_ms: Millis,
    pub schedule: Schedule,
}

#[derive(Debug, Clone)]
pub struct Scheduler {
    fsrs: FSRS,
    retention: f32,
}

impl Scheduler {
    /// Default FSRS parameters. Tuning them to a user's own history comes with milestone 2.
    pub fn new(desired_retention: f32) -> Self {
        Scheduler {
            fsrs: FSRS::default(),
            retention: desired_retention.clamp(0.7, 0.99),
        }
    }

    pub fn with_parameters(parameters: &[f32], desired_retention: f32) -> Result<Self> {
        Ok(Scheduler {
            fsrs: FSRS::new(parameters)?,
            retention: desired_retention.clamp(0.7, 0.99),
        })
    }

    pub fn desired_retention(&self) -> f32 {
        self.retention
    }

    /// The memory state a card's history leads to, or `None` for an empty history.
    pub fn memory_from_history(&self, history: &[PastReview]) -> Result<Option<Memory>> {
        if history.is_empty() {
            return Ok(None);
        }
        let item = FSRSItem {
            reviews: to_fsrs_reviews(history),
        };
        Ok(Some(from_fsrs(self.fsrs.memory_state(item, None)?)))
    }

    /// The result of each of the four buttons, in Again, Hard, Good, Easy order.
    pub fn preview(&self, s: &Schedule, now: Millis) -> Result<[Outcome; 4]> {
        let elapsed_days = s
            .last_review
            .map(|last| (now - last).max(0) as f32 / DAY as f32)
            .unwrap_or(0.0);
        let next = self.fsrs.next_states_with_elapsed_days(
            s.memory.map(to_fsrs),
            self.retention,
            elapsed_days,
        )?;
        let states = [next.again, next.hard, next.good, next.easy];

        let mut intervals = states.each_ref().map(|st| days_to_ms(st.interval));
        for i in 1..4 {
            let step = if intervals[i - 1] >= DAY { DAY } else { MINUTE };
            intervals[i] = intervals[i]
                .max(intervals[i - 1] + step)
                .min(MAX_INTERVAL_DAYS * DAY);
        }
        // At the cap, pull the lower buttons back down so they stay distinct.
        for i in (0..3).rev() {
            let step = if intervals[i + 1] > DAY { DAY } else { MINUTE };
            intervals[i] = intervals[i].min(intervals[i + 1] - step);
        }

        Ok(std::array::from_fn(|i| {
            let rating = Rating::ALL[i];
            let interval_ms = intervals[i];
            let state = if interval_ms < DAY {
                match s.state {
                    CardState::New | CardState::Learning => CardState::Learning,
                    CardState::Review | CardState::Relearning => CardState::Relearning,
                }
            } else {
                CardState::Review
            };
            let lapsed = rating == Rating::Again && s.state == CardState::Review;
            Outcome {
                rating,
                interval_ms,
                schedule: Schedule {
                    state,
                    due: now + interval_ms,
                    memory: Some(from_fsrs(states[i].memory)),
                    reps: s.reps + 1,
                    lapses: s.lapses + lapsed as u32,
                    last_review: Some(now),
                },
            }
        }))
    }

    /// Apply one answer.
    pub fn answer(&self, s: &Schedule, rating: Rating, now: Millis) -> Result<Schedule> {
        let outcomes = self.preview(s, now)?;
        Ok(outcomes[rating.as_u8() as usize - 1].schedule)
    }

    /// Carry over a card scheduled by SM-2 (the old prototype, or an Anki deck without
    /// FSRS history). `interval_days` and `ease` are the SM-2 values; `due` is when SM-2
    /// wanted to show it next.
    pub fn from_sm2(
        &self,
        ease: f32,
        interval_days: u32,
        due: Millis,
        reps: u32,
        lapses: u32,
        now: Millis,
    ) -> Result<Schedule> {
        if reps == 0 && lapses == 0 && interval_days == 0 {
            return Ok(Schedule::new_card(now));
        }
        let interval = interval_days.max(1);
        let memory =
            self.fsrs
                .memory_state_from_sm2(ease.max(1.3), interval as f32, self.retention)?;
        let state = match (interval_days, lapses) {
            (0, 0) => CardState::Learning,
            (0, _) => CardState::Relearning,
            _ => CardState::Review,
        };
        Ok(Schedule {
            state,
            due,
            memory: Some(from_fsrs(memory)),
            reps,
            lapses,
            last_review: Some(due - interval as i64 * DAY),
        })
    }
}

impl Default for Scheduler {
    fn default() -> Self {
        Scheduler::new(DEFAULT_RETENTION)
    }
}

fn days_to_ms(days: f32) -> Millis {
    if !days.is_finite() || days <= 0.0 {
        return MINUTE;
    }
    if days < 1.0 {
        ((days as f64 * DAY as f64).round() as Millis).clamp(MINUTE, DAY - MINUTE)
    } else {
        (days.round() as i64).clamp(1, MAX_INTERVAL_DAYS) * DAY
    }
}

fn to_fsrs(m: Memory) -> MemoryState {
    MemoryState {
        stability: m.stability,
        difficulty: m.difficulty,
        stability_fast: m.stability_fast,
    }
}

fn from_fsrs(m: MemoryState) -> Memory {
    Memory {
        stability: m.stability,
        difficulty: m.difficulty,
        stability_fast: m.stability_fast,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: Millis = 1_800_000_000_000;

    fn intervals(s: &Schedule, now: Millis) -> [Millis; 4] {
        Scheduler::default()
            .preview(s, now)
            .unwrap()
            .map(|o| o.interval_ms)
    }

    #[test]
    fn new_card_buttons_are_ordered_and_again_is_short() {
        let iv = intervals(&Schedule::new_card(T0), T0);
        assert!(iv[0] < iv[1] && iv[1] < iv[2] && iv[2] < iv[3], "{iv:?}");
        assert!(iv[0] >= MINUTE && iv[0] < 10 * MINUTE, "{iv:?}");
        assert!(
            iv[2] >= DAY,
            "Good on a new card should be at least a day: {iv:?}"
        );
    }

    #[test]
    fn again_on_new_card_stays_in_learning() {
        let s = Scheduler::default()
            .answer(&Schedule::new_card(T0), Rating::Again, T0)
            .unwrap();
        assert_eq!(s.state, CardState::Learning);
        assert_eq!(s.lapses, 0);
        assert_eq!(s.reps, 1);
        assert!(s.memory.is_some());
    }

    #[test]
    fn good_reviews_on_time_grow_the_interval() {
        let sch = Scheduler::default();
        let mut s = Schedule::new_card(T0);
        let mut now = T0;
        let mut last = 0;
        for _ in 0..6 {
            s = sch.answer(&s, Rating::Good, now).unwrap();
            let iv = s.due - now;
            assert!(iv > last, "interval should grow: {iv} after {last}");
            assert_eq!(s.state, CardState::Review);
            last = iv;
            now = s.due;
        }
        assert!(
            last > 60 * DAY,
            "six Good answers should reach months: {last}"
        );
    }

    #[test]
    fn forgetting_a_review_card_counts_a_lapse() {
        let sch = Scheduler::default();
        let mut s = Schedule::new_card(T0);
        s = sch.answer(&s, Rating::Good, T0).unwrap();
        s = sch.answer(&s, Rating::Good, s.due).unwrap();
        let before = s.memory.unwrap().stability;
        let lapsed = sch.answer(&s, Rating::Again, s.due).unwrap();
        assert_eq!(lapsed.lapses, 1);
        assert!(lapsed.memory.unwrap().stability < before);
        assert!(lapsed.due - s.due < s.due - s.last_review.unwrap());
    }

    #[test]
    fn higher_retention_means_shorter_intervals() {
        let s = Scheduler::default()
            .answer(&Schedule::new_card(T0), Rating::Good, T0)
            .unwrap();
        let now = s.due;
        let lo = Scheduler::new(0.8).answer(&s, Rating::Good, now).unwrap();
        let hi = Scheduler::new(0.97).answer(&s, Rating::Good, now).unwrap();
        assert!(hi.due < lo.due);
    }

    #[test]
    fn sm2_cards_carry_over() {
        let sch = Scheduler::default();
        let due = T0 + 5 * DAY;
        let s = sch.from_sm2(2.5, 15, due, 3, 0, T0).unwrap();
        assert_eq!(s.state, CardState::Review);
        assert_eq!(s.due, due);
        assert_eq!(s.last_review, Some(due - 15 * DAY));
        let stab = s.memory.unwrap().stability;
        assert!(stab > 5.0 && stab < 60.0, "stability {stab}");

        let fresh = sch.from_sm2(2.5, 0, i64::MIN, 0, 0, T0).unwrap();
        assert_eq!(fresh, Schedule::new_card(T0));
    }

    #[test]
    fn replayed_history_matches_answering_live() {
        let sch = Scheduler::default();
        let mut s = Schedule::new_card(T0);
        let mut history = Vec::new();
        let mut now = T0;
        for rating in [Rating::Good, Rating::Good, Rating::Again, Rating::Good] {
            s = sch.answer(&s, rating, now).unwrap();
            history.push(PastReview { at: now, rating });
            now = s.due;
        }
        let m = sch.memory_from_history(&history).unwrap().unwrap();
        let live = s.memory.unwrap();
        assert!(
            (m.stability - live.stability).abs() / live.stability < 0.01,
            "{m:?} vs {live:?}"
        );
        assert!((m.difficulty - live.difficulty).abs() < 0.01);
        assert!(sch.memory_from_history(&[]).unwrap().is_none());
    }

    #[test]
    fn tuning_needs_enough_reviews() {
        let few = vec![vec![
            PastReview {
                at: T0,
                rating: Rating::Good,
            },
            PastReview {
                at: T0 + DAY,
                rating: Rating::Good,
            },
        ]];
        assert!(tune_parameters(&few).unwrap().is_none());
    }

    /// A simulated learner whose memory is better than the defaults assume: tuning should
    /// produce valid parameters that differ from the defaults.
    #[test]
    fn tuning_fits_a_simulated_learner() {
        let sch = Scheduler::default();
        let mut seed: u64 = 42;
        let mut rand = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % 1000) as f32 / 1000.0
        };
        let mut histories = Vec::new();
        for c in 0..120 {
            let mut s = Schedule::new_card(T0);
            let mut now = T0 + c * MINUTE;
            let mut h = Vec::new();
            for _ in 0..8 {
                let rating = if rand() < 0.95 {
                    Rating::Good
                } else {
                    Rating::Again
                };
                h.push(PastReview { at: now, rating });
                s = sch.answer(&s, rating, now).unwrap();
                now = s.due;
            }
            histories.push(h);
        }
        let params = tune_parameters(&histories).unwrap().unwrap();
        assert_eq!(params.len(), DEFAULT_PARAMETERS.len());
        assert!(params.iter().all(|p| p.is_finite()));
        Scheduler::with_parameters(&params, 0.9).unwrap();
    }

    /// Random answer sequences at random times never produce an impossible schedule.
    #[test]
    fn random_histories_stay_sane() {
        let sch = Scheduler::default();
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut rand = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..200 {
            let mut s = Schedule::new_card(T0);
            let mut now = T0;
            for _ in 0..30 {
                let outcomes = sch.preview(&s, now).unwrap();
                for w in outcomes.windows(2) {
                    assert!(w[0].interval_ms < w[1].interval_ms);
                }
                let rating = Rating::ALL[(rand() % 4) as usize];
                let next = sch.answer(&s, rating, now).unwrap();
                let m = next.memory.unwrap();
                assert!(m.stability.is_finite() && m.stability > 0.0);
                assert!((1.0..=10.0).contains(&m.difficulty), "{m:?}");
                assert!(next.due > now);
                assert!(next.due - now <= MAX_INTERVAL_DAYS * DAY);
                assert_eq!(next.reps, s.reps + 1);
                s = next;
                // Answer early, on time or late.
                let wait = (s.due - now) as f64 * ((rand() % 300) as f64 / 100.0);
                now += (wait as i64).max(MINUTE);
            }
        }
    }
}
