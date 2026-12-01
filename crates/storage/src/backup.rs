//! Local backups, until sync exists.
//!
//! - A rolling daily backup of the database in `collection/backups/` (the last 7 days).
//!   Media files are never deleted or changed (they're named by their hash), so a database
//!   backup plus the media folder is a complete collection.
//! - Manual backups, and an automatic one before every restore, so a restore can be undone.
//! - Export of the whole collection (database and media) to one zip, and restore from it.
//!
//! Backups are consistent copies made with SQLite's `VACUUM INTO`, safe while the app runs.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::Serialize;

use crate::{Collection, MIGRATIONS, Result, StorageError, migrate};

/// Daily backups kept.
pub const KEEP_DAILY: usize = 7;
const DB_IN_ZIP: &str = "collection.sqlite";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BackupInfo {
    pub name: String,
    pub path: String,
    /// "daily", "manual" or "before-restore".
    pub kind: String,
    pub size: u64,
    /// Modification time, milliseconds since the epoch.
    pub modified: i64,
}

impl Collection {
    pub fn backups_dir(&self) -> PathBuf {
        self.dir.join("backups")
    }

    /// Copy the database to `backups/<kind>-<stamp>.sqlite`. `stamp` is a local date and
    /// time from the caller, such as `2026-11-30_093000`.
    pub fn create_backup(&self, kind: &str, stamp: &str) -> Result<BackupInfo> {
        let dir = self.backups_dir();
        fs::create_dir_all(&dir)?;
        let mut path = dir.join(format!("{kind}-{stamp}.sqlite"));
        let mut n = 1;
        while path.exists() {
            n += 1;
            path = dir.join(format!("{kind}-{stamp}-{n}.sqlite"));
        }
        self.vacuum_into(&path)?;
        info(&path)
    }

    fn vacuum_into(&self, path: &Path) -> Result<()> {
        self.conn.execute(
            "VACUUM INTO ?1",
            [path.to_str().ok_or(StorageError::NotABackup)?],
        )?;
        Ok(())
    }

    /// Make today's daily backup unless one exists, and keep only the newest
    /// [`KEEP_DAILY`]. `day` is the local date (`2026-11-30`); returns the new backup, if
    /// one was made.
    pub fn daily_backup(&self, day: &str, stamp: &str) -> Result<Option<BackupInfo>> {
        let prefix = format!("daily-{day}");
        let exists = self
            .list_backups()?
            .iter()
            .any(|b| b.name.starts_with(&prefix));
        if exists {
            return Ok(None);
        }
        let made = self.create_backup("daily", stamp)?;
        let mut daily: Vec<BackupInfo> = self
            .list_backups()?
            .into_iter()
            .filter(|b| b.kind == "daily")
            .collect();
        // Names sort by date; newest first.
        daily.sort_by(|a, b| b.name.cmp(&a.name));
        for old in daily.into_iter().skip(KEEP_DAILY) {
            fs::remove_file(&old.path)?;
        }
        Ok(Some(made))
    }

    /// Backups, newest first.
    pub fn list_backups(&self) -> Result<Vec<BackupInfo>> {
        let dir = self.backups_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "sqlite") {
                out.push(info(&path)?);
            }
        }
        out.sort_by(|a, b| b.modified.cmp(&a.modified).then(b.name.cmp(&a.name)));
        Ok(out)
    }

    /// Replace the collection's database with a backup (`.sqlite`) or an exported
    /// collection (`.zip`, whose media is added too). A backup of the current state is
    /// made first, so this can be undone.
    pub fn restore(&mut self, path: &Path, stamp: &str) -> Result<BackupInfo> {
        let is_zip = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        let db_path = if is_zip {
            let tmp = self.backups_dir().join(format!(".restore-{stamp}.tmp"));
            fs::create_dir_all(self.backups_dir())?;
            self.unzip_collection(path, &tmp)?;
            tmp
        } else {
            path.to_path_buf()
        };
        let result = (|| {
            check_backup(&db_path)?;
            let safety = self.create_backup("before-restore", stamp)?;
            self.conn.restore(
                rusqlite::MAIN_DB,
                &db_path,
                None::<fn(rusqlite::backup::Progress)>,
            )?;
            migrate(&mut self.conn)?;
            self.ensure_builtin_note_types()?;
            Ok(safety)
        })();
        if is_zip {
            let _ = fs::remove_file(&db_path);
        }
        result
    }

    /// Extract the database from an exported zip to `db_out`, adding its media to the
    /// media store.
    fn unzip_collection(&self, zip_path: &Path, db_out: &Path) -> Result<()> {
        let file = fs::File::open(zip_path)?;
        let mut zip = zip::ZipArchive::new(file).map_err(|_| StorageError::NotABackup)?;
        let mut found = false;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            let Some(name) = entry.enclosed_name() else {
                continue;
            };
            if name == Path::new(DB_IN_ZIP) {
                let mut out = fs::File::create(db_out)?;
                std::io::copy(&mut entry, &mut out)?;
                found = true;
            } else if name.starts_with("media") && entry.is_file() {
                let mut bytes = Vec::with_capacity(entry.size() as usize);
                entry.read_to_end(&mut bytes)?;
                // Re-adding checks the type and hash, so a tampered file can't land under
                // the wrong name.
                if let Ok((sha, mime)) = self.media.put(&bytes) {
                    let original = name.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if original == sha {
                        self.conn.execute(
                            "INSERT OR IGNORE INTO media (sha256, mime, size, created_at)
                             VALUES (?1, ?2, ?3, 0)",
                            rusqlite::params![sha, mime, bytes.len() as i64],
                        )?;
                    }
                }
            }
        }
        if !found {
            return Err(StorageError::NotABackup);
        }
        Ok(())
    }

    /// Export the whole collection (database and media) to a zip at `dest`.
    pub fn export_zip(&self, dest: &Path, stamp: &str) -> Result<u64> {
        fs::create_dir_all(self.backups_dir())?;
        let tmp = self.backups_dir().join(format!(".export-{stamp}.tmp"));
        let _ = fs::remove_file(&tmp);
        self.vacuum_into(&tmp)?;
        let result = (|| {
            let out = fs::File::create(dest)?;
            let mut zip = zip::ZipWriter::new(out);
            let deflate = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            // Images and audio are already compressed.
            let stored = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .large_file(true);
            zip.start_file(DB_IN_ZIP, deflate.large_file(true))?;
            std::io::copy(&mut fs::File::open(&tmp)?, &mut zip)?;
            let media = self.media.dir().to_path_buf();
            if media.exists() {
                for sub in fs::read_dir(&media)? {
                    let sub = sub?.path();
                    if !sub.is_dir() {
                        continue;
                    }
                    for f in fs::read_dir(&sub)? {
                        let f = f?.path();
                        let (Some(dir), Some(name)) = (
                            sub.file_name().and_then(|n| n.to_str()),
                            f.file_name().and_then(|n| n.to_str()),
                        ) else {
                            continue;
                        };
                        if !crate::media::is_sha256(name) {
                            continue;
                        }
                        zip.start_file(format!("media/{dir}/{name}"), stored)?;
                        std::io::copy(&mut fs::File::open(&f)?, &mut zip)?;
                    }
                }
            }
            zip.finish()?.flush()?;
            Ok(fs::metadata(dest)?.len())
        })();
        let _ = fs::remove_file(&tmp);
        result
    }
}

fn info(path: &Path) -> Result<BackupInfo> {
    let meta = fs::metadata(path)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let kind = ["daily", "manual", "before-restore"]
        .into_iter()
        .find(|k| name.starts_with(&format!("{k}-")))
        .unwrap_or("other")
        .to_string();
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Ok(BackupInfo {
        name,
        path: path.display().to_string(),
        kind,
        size: meta.len(),
        modified,
    })
}

/// A backup must be a SQLite file with this app's tables, from this version or older.
fn check_backup(path: &Path) -> Result<()> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| StorageError::NotABackup)?;
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|_| StorageError::NotABackup)?;
    if version > MIGRATIONS.len() as i64 {
        return Err(StorageError::TooNew(version));
    }
    let has_tables = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'cards'",
            [],
            |_| Ok(()),
        )
        .optional()
        .map_err(|_| StorageError::NotABackup)?
        .is_some();
    if version < 1 || !has_tables {
        return Err(StorageError::NotABackup);
    }
    Ok(())
}
