//! Review statistics and tuning FSRS to the user's own history. Only spaced repetition
//! answers (mode `srs`) count; study mode answers are logged separately and never change
//! schedules.

use rusqlite::params;
use serde::Serialize;
use study_core::{DAY, Millis, Rating};
use study_srs::{MIN_REVIEWS_TO_TUNE, PastReview};

use crate::{Collection, DayWindow, FSRS_PARAMS_SETTING, Result};

/// How far back streaks are counted.
pub(crate) const YEAR_DAYS: i64 = 366;

/// Days of history and forecast shown.
pub const STATS_DAYS: usize = 30;
/// A card is "mature" once FSRS expects to remember it for three weeks.
const MATURE_DAYS: f32 = 21.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DayStat {
    pub reviews: u32,
    pub correct: u32,
    pub minutes: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stats {
    pub today: DayStat,
    pub new_cards: u32,
    pub learning_cards: u32,
    pub young_cards: u32,
    pub mature_cards: u32,
    /// Reviews per day, oldest first; the last entry is today.
    pub history: Vec<DayStat>,
    /// Cards due per day from today on; today includes overdue cards.
    pub forecast: Vec<u32>,
    /// Share of review cards remembered over the last 30 days ("true retention"), once
    /// there are enough answers to say.
    pub retention: Option<f32>,
    /// Days in a row with at least one review, ending today (or yesterday, if today has
    /// none yet).
    pub streak: u32,
    pub total_reviews: u32,
    /// Study mode answers (Learn, Write, Test...) in the last 30 days.
    pub mode_answers: u32,
    /// Whether FSRS has been tuned to this user, and how many reviews it can learn from.
    pub tuned: bool,
    pub tunable_reviews: u32,
    pub reviews_needed_to_tune: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TuneReport {
    /// False when there weren't enough reviews yet; nothing changed.
    pub applied: bool,
    pub reviews: u32,
    pub needed: u32,
    /// Cards whose memory state was recomputed with the new parameters.
    pub cards_updated: u32,
}

impl Collection {
    /// Statistics for one deck, or every deck.
    pub fn stats(&self, deck_id: Option<&str>, w: DayWindow) -> Result<Stats> {
        let deck_filter = if deck_id.is_some() {
            "AND c.deck_id = ?1"
        } else {
            "AND ?1 IS NULL"
        };
        let span_start = w.day_start - (STATS_DAYS as i64 - 1) * DAY;

        let mut history = vec![
            DayStat {
                reviews: 0,
                correct: 0,
                minutes: 0.0
            };
            STATS_DAYS
        ];
        {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT r.at, r.rating, r.elapsed_ms FROM review_log r JOIN cards c ON c.id = r.card_id
                 WHERE r.mode = 'srs' AND r.at >= ?2 AND r.at < ?3 {deck_filter}"
            ))?;
            let mut rows = stmt.query(params![deck_id, span_start, w.day_end])?;
            while let Some(r) = rows.next()? {
                let at: Millis = r.get(0)?;
                let rating: u8 = r.get(1)?;
                let ms: i64 = r.get(2)?;
                let i = ((at - span_start) / DAY).clamp(0, STATS_DAYS as i64 - 1) as usize;
                history[i].reviews += 1;
                history[i].correct += (rating > 1) as u32;
                history[i].minutes += ms as f32 / 60_000.0;
            }
        }

        let (new_cards, learning_cards, young_cards, mature_cards): (u32, u32, u32, u32) =
            self.conn.query_row(
                &format!(
                    "SELECT COALESCE(SUM(state = 0), 0), COALESCE(SUM(state IN (1, 3)), 0),
                            COALESCE(SUM(state = 2 AND stability < ?2), 0),
                            COALESCE(SUM(state = 2 AND stability >= ?2), 0)
                     FROM cards c WHERE deleted_at IS NULL {deck_filter}"
                ),
                params![deck_id, MATURE_DAYS],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;

        let mut forecast = vec![0u32; STATS_DAYS];
        {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT due FROM cards c WHERE deleted_at IS NULL AND state != 0 AND due < ?2 {deck_filter}"
            ))?;
            let horizon = w.day_start + STATS_DAYS as i64 * DAY;
            let mut rows = stmt.query(params![deck_id, horizon])?;
            while let Some(r) = rows.next()? {
                let due: Millis = r.get(0)?;
                let i = ((due - w.day_start).max(0) / DAY) as usize;
                forecast[i.min(STATS_DAYS - 1)] += 1;
            }
        }

        let (answered, remembered): (u32, u32) = self.conn.query_row(
            &format!(
                "SELECT COUNT(*), COALESCE(SUM(r.rating > 1), 0) FROM review_log r
                 JOIN cards c ON c.id = r.card_id
                 WHERE r.mode = 'srs' AND r.prev_state = 2 AND r.at >= ?2 {deck_filter}"
            ),
            params![deck_id, span_start],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let retention = (answered >= 20).then(|| remembered as f32 / answered as f32);

        let total_reviews: u32 = self.conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM review_log r JOIN cards c ON c.id = r.card_id
                 WHERE r.mode = 'srs' {deck_filter}"
            ),
            params![deck_id],
            |r| r.get(0),
        )?;
        let mode_answers: u32 = self.conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM review_log r JOIN cards c ON c.id = r.card_id
                 WHERE r.mode != 'srs' AND r.at >= ?2 {deck_filter}"
            ),
            params![deck_id, span_start],
            |r| r.get(0),
        )?;

        let streak = self.streak(w)?;
        let tunable = self.tunable_reviews()?;
        Ok(Stats {
            today: history[STATS_DAYS - 1],
            new_cards,
            learning_cards,
            young_cards,
            mature_cards,
            history,
            forecast,
            retention,
            streak,
            total_reviews,
            mode_answers,
            tuned: self.setting(FSRS_PARAMS_SETTING)?.is_some(),
            tunable_reviews: tunable,
            reviews_needed_to_tune: MIN_REVIEWS_TO_TUNE as u32,
        })
    }

    /// Days with spaced repetition reviews, finished lessons or a streak repair, over the
    /// last [`YEAR_DAYS`] days, numbered so that today is `YEAR_DAYS - 1`.
    pub(crate) fn study_days(&self, w: DayWindow) -> Result<std::collections::HashSet<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT (at - ?1) / ?2 FROM (
                SELECT at FROM review_log WHERE mode = 'srs'
                UNION ALL SELECT at FROM xp_log)
             WHERE at >= ?1 AND at < ?3",
        )?;
        let start = w.day_start - (YEAR_DAYS - 1) * DAY;
        let days = stmt
            .query_map(params![start, DAY, w.day_end], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(days)
    }

    /// Consecutive study days (reviews or lessons) up to today, or up to yesterday while
    /// today has nothing yet.
    pub(crate) fn streak(&self, w: DayWindow) -> Result<u32> {
        let days = self.study_days(w)?;
        let today = YEAR_DAYS - 1;
        let mut d = if days.contains(&today) {
            today
        } else {
            today - 1
        };
        let mut n = 0;
        while d >= 0 && days.contains(&d) {
            n += 1;
            d -= 1;
        }
        Ok(n)
    }

    /// Reviews FSRS could learn from: every spaced repetition answer after a card's first.
    fn tunable_reviews(&self) -> Result<u32> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) - COUNT(DISTINCT card_id) FROM review_log WHERE mode = 'srs'",
            [],
            |r| r.get(0),
        )?)
    }

    fn histories(&self) -> Result<Vec<(String, Vec<PastReview>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT r.card_id, r.at, r.rating FROM review_log r JOIN cards c ON c.id = r.card_id
             WHERE r.mode = 'srs' AND c.deleted_at IS NULL ORDER BY r.card_id, r.at",
        )?;
        let mut out: Vec<(String, Vec<PastReview>)> = Vec::new();
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let card: String = r.get(0)?;
            let Some(rating) = Rating::from_u8(r.get(2)?) else {
                continue;
            };
            let review = PastReview {
                at: r.get(1)?,
                rating,
            };
            match out.last_mut() {
                Some((c, h)) if *c == card => h.push(review),
                _ => out.push((card, vec![review])),
            }
        }
        Ok(out)
    }

    /// Fit FSRS to this user's reviews, if there are enough, and recompute every card's
    /// memory state with the new parameters. Due dates stay as they are; new intervals
    /// apply from each card's next answer. Takes seconds: call it off the UI thread.
    pub fn tune_fsrs(&mut self, now: Millis) -> Result<TuneReport> {
        let histories = self.histories()?;
        let reviews = self.tunable_reviews()?;
        let only: Vec<Vec<PastReview>> = histories.iter().map(|(_, h)| h.clone()).collect();
        let Some(params) = study_srs::tune_parameters(&only)? else {
            return Ok(TuneReport {
                applied: false,
                reviews,
                needed: MIN_REVIEWS_TO_TUNE as u32,
                cards_updated: 0,
            });
        };
        let scheduler = study_srs::Scheduler::with_parameters(&params, 0.9)?;
        let updated = self.recompute_memory(&histories, &scheduler, now)?;
        self.set_setting(FSRS_PARAMS_SETTING, &serde_json::to_string(&params)?)?;
        Ok(TuneReport {
            applied: true,
            reviews,
            needed: MIN_REVIEWS_TO_TUNE as u32,
            cards_updated: updated,
        })
    }

    /// Go back to the default FSRS parameters.
    pub fn reset_fsrs(&mut self, now: Millis) -> Result<()> {
        self.conn
            .execute("DELETE FROM settings WHERE key = ?1", [FSRS_PARAMS_SETTING])?;
        let histories = self.histories()?;
        self.recompute_memory(&histories, &study_srs::Scheduler::default(), now)?;
        Ok(())
    }

    fn recompute_memory(
        &mut self,
        histories: &[(String, Vec<PastReview>)],
        scheduler: &study_srs::Scheduler,
        now: Millis,
    ) -> Result<u32> {
        let tx = self.conn.transaction()?;
        let mut updated = 0;
        for (card, history) in histories {
            if let Some(m) = scheduler.memory_from_history(history)? {
                tx.execute(
                    "UPDATE cards SET stability = ?2, difficulty = ?3, stability_fast = ?4, updated_at = ?5
                     WHERE id = ?1",
                    params![card, m.stability, m.difficulty, m.stability_fast, now],
                )?;
                updated += 1;
            }
        }
        tx.commit()?;
        Ok(updated)
    }
}
