//! Courses (lesson paths), the starter courses installed from the app's bundled data, and
//! XP and streaks. Units themselves live in `lesson_units` (see [`crate::materials`]); a
//! course only lists their ids in order, so a unit made from the learner's material can
//! also sit on a path.

use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use study_core::{DAY, Millis};
use study_lessons::Unit;
use study_lessons::path::Course;
use study_lessons::starter::{self, StarterCourse};

use crate::stats::YEAR_DAYS;
use crate::{Collection, DayWindow, Result, StorageError};

/// A missed day can be repaired once in this many days.
pub const REPAIR_EVERY_DAYS: i64 = 7;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Progress {
    pub xp_today: u32,
    pub xp_total: u32,
    /// Study days in a row (lessons or spaced repetition), as in Stats.
    pub streak: u32,
    /// Yesterday was missed after a study day, and no repair was used this week.
    pub can_repair: bool,
}

impl Collection {
    pub fn save_course(&self, c: &Course) -> Result<()> {
        self.conn.execute(
            "INSERT INTO courses (id, title, starter_key, data, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET title = excluded.title, data = excluded.data,
                updated_at = excluded.updated_at",
            params![
                c.id,
                c.title,
                c.starter.as_ref().map(|s| &s.key),
                serde_json::to_string(c)?,
                c.created_at,
                c.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn course(&self, id: &str) -> Result<Course> {
        let data: String = self
            .conn
            .query_row(
                "SELECT data FROM courses WHERE id = ?1 AND deleted_at IS NULL",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(StorageError::NotFound("course"))?;
        Ok(serde_json::from_str(&data)?)
    }

    /// Every course, oldest first.
    pub fn courses(&self) -> Result<Vec<Course>> {
        let mut stmt = self
            .conn
            .prepare("SELECT data FROM courses WHERE deleted_at IS NULL ORDER BY created_at, id")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|d| Ok(serde_json::from_str(&d?)?)).collect()
    }

    /// A course's units in path order. Units deleted elsewhere (with their material) are
    /// left out.
    pub fn course_units(&self, c: &Course) -> Result<Vec<Unit>> {
        let mut out = Vec::with_capacity(c.units.len());
        for id in &c.units {
            match self.unit(id) {
                Ok(u) => out.push(u),
                Err(StorageError::NotFound(_)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    /// Delete a course and the units that only it had (starter, deck and topic units).
    /// Units made from material stay with the material.
    pub fn delete_course(&self, id: &str, now: Millis) -> Result<()> {
        let c = self.course(id)?;
        let others: Vec<Course> = self.courses()?.into_iter().filter(|o| o.id != id).collect();
        for u in self.course_units(&c)? {
            let shared = others.iter().any(|o| o.units.contains(&u.id));
            if u.material_id.is_none() && !shared {
                self.delete_unit(&u.id, now)?;
            }
        }
        self.conn.execute(
            "UPDATE courses SET deleted_at = ?2, data = '{}' WHERE id = ?1",
            params![id, now],
        )?;
        Ok(())
    }

    fn starter_course(&self, key: &str) -> Result<Option<Course>> {
        let data: Option<String> = self
            .conn
            .query_row(
                "SELECT data FROM courses WHERE starter_key = ?1 AND deleted_at IS NULL",
                [key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(data.map(|d| serde_json::from_str(&d)).transpose()?)
    }

    /// Add a bundled starter course to the learner's courses (or return it, if it's
    /// there already). Units go first: if saving the course fails, installing again
    /// simply overwrites them.
    pub fn install_starter(&self, s: &StarterCourse, now: Millis) -> Result<Course> {
        if let Some(c) = self.starter_course(&s.key)? {
            return Ok(c);
        }
        for u in s.units(now) {
            self.save_unit(&u)?;
        }
        let c = s.course(now);
        self.save_course(&c)?;
        Ok(c)
    }

    /// Bring installed starter courses up to the bundled version, keeping progress. Units
    /// the learner added to the course stay after the starter's own. Returns how many
    /// courses changed.
    pub fn update_starters(&self, now: Millis) -> Result<u32> {
        let mut changed = 0;
        for mut c in self.courses()? {
            let Some(r) = &c.starter else { continue };
            let Some(s) = starter::find(&r.key) else {
                continue;
            };
            if r.version >= s.version {
                continue;
            }
            let fresh = s.units(now);
            let new_ids: Vec<String> = fresh.iter().map(|u| u.id.clone()).collect();
            let old_starter_ids: Vec<String> = c
                .units
                .iter()
                .filter(|id| id.starts_with(&format!("starter-{}-", s.key)))
                .cloned()
                .collect();
            for mut u in fresh {
                if let Ok(old) = self.unit(&u.id) {
                    u.keep_progress_from(&old);
                    u.created_at = old.created_at;
                }
                self.save_unit(&u)?;
            }
            for id in old_starter_ids.iter().filter(|id| !new_ids.contains(id)) {
                self.delete_unit(id, now)?;
            }
            let own: Vec<String> = c
                .units
                .iter()
                .filter(|id| !old_starter_ids.contains(id) && !new_ids.contains(id))
                .cloned()
                .collect();
            c.units = new_ids.into_iter().chain(own).collect();
            c.title = s.title.clone();
            c.description = s.description.clone();
            c.starter = s.course(now).starter;
            c.updated_at = now;
            self.save_course(&c)?;
            changed += 1;
        }
        Ok(changed)
    }

    pub fn log_xp(&self, xp: u32, source: &str, at: Millis) -> Result<()> {
        self.conn.execute(
            "INSERT INTO xp_log (at, xp, source) VALUES (?1, ?2, ?3)",
            params![at, xp, source],
        )?;
        Ok(())
    }

    pub fn progress(&self, w: DayWindow) -> Result<Progress> {
        let (xp_today, xp_total): (u32, u32) = self.conn.query_row(
            "SELECT COALESCE(SUM(CASE WHEN at >= ?1 AND at < ?2 THEN xp END), 0),
                    COALESCE(SUM(xp), 0) FROM xp_log",
            params![w.day_start, w.day_end],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(Progress {
            xp_today,
            xp_total,
            streak: self.streak(w)?,
            can_repair: self.can_repair(w)?,
        })
    }

    fn can_repair(&self, w: DayWindow) -> Result<bool> {
        let days = self.study_days(w)?;
        let today = YEAR_DAYS - 1;
        if days.contains(&(today - 1)) || !days.contains(&(today - 2)) {
            return Ok(false);
        }
        let since = w.day_start - REPAIR_EVERY_DAYS * DAY;
        let used: u32 = self.conn.query_row(
            "SELECT COUNT(*) FROM xp_log WHERE source = 'repair' AND at >= ?1",
            [since],
            |r| r.get(0),
        )?;
        Ok(used == 0)
    }

    /// Fill in yesterday so the streak carries on. False when a repair isn't allowed.
    pub fn repair_streak(&self, w: DayWindow) -> Result<bool> {
        if !self.can_repair(w)? {
            return Ok(false);
        }
        self.log_xp(0, "repair", w.day_start - DAY)?;
        Ok(true)
    }
}
