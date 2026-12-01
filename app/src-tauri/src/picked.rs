//! Files the user picks in the system file dialog.
//!
//! On desktop the dialog gives a plain path. On phones it gives a URL instead: Android
//! hands out `content://` URIs (the file may live in Drive or Downloads and has no path),
//! and iOS gives security-scoped `file://` URLs. The fs plugin opens all of these, so every
//! command that takes a picked file goes through here rather than `std::fs`.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};

use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_fs::{FilePath, FsExt, OpenOptions};

fn file_path(picked: &str) -> FilePath {
    FilePath::from_str(picked).unwrap_or_else(|e| match e {})
}

/// Open a picked file for reading.
pub fn open<R: Runtime>(app: &AppHandle<R>, picked: &str) -> std::io::Result<std::fs::File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    app.fs().open(file_path(picked), opts)
}

/// Read a picked file whole, refusing files over `limit` bytes with `too_large`.
pub fn read<R: Runtime>(
    app: &AppHandle<R>,
    picked: &str,
    limit: u64,
    too_large: &str,
) -> Result<Vec<u8>, String> {
    let mut file = open(app, picked).map_err(|e| e.to_string())?;
    // Some Android providers don't report a size, so also stop reading past the limit.
    if file.metadata().map(|m| m.len()).unwrap_or(0) > limit {
        return Err(too_large.to_string());
    }
    let mut bytes = Vec::new();
    file.by_ref()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(too_large.to_string());
    }
    Ok(bytes)
}

/// A temporary file in the app's cache folder, removed when dropped.
pub struct TempFile(PathBuf);

impl TempFile {
    fn new<R: Runtime>(app: &AppHandle<R>, ext: &str) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = app
            .path()
            .app_cache_dir()
            .map_err(std::io::Error::other)?
            .join("picked");
        std::fs::create_dir_all(&dir)?;
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        Ok(TempFile(
            dir.join(format!("{}-{n}.{ext}", std::process::id())),
        ))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A picked file as a real path on disk, for code that needs one (SQLite restores, the
/// prototype deck reader). Plain paths are used as they are; URLs are copied to the cache
/// first, named by their contents since `content://` URIs carry no file extension.
pub enum LocalFile {
    Direct(PathBuf),
    Copy(TempFile),
}

impl LocalFile {
    pub fn path(&self) -> &Path {
        match self {
            LocalFile::Direct(p) => p,
            LocalFile::Copy(t) => t.path(),
        }
    }
}

pub fn local<R: Runtime>(app: &AppHandle<R>, picked: &str) -> std::io::Result<LocalFile> {
    if let FilePath::Path(p) = file_path(picked) {
        return Ok(LocalFile::Direct(p));
    }
    let mut src = open(app, picked)?;
    let mut magic = [0u8; 16];
    let n = read_up_to(&mut src, &mut magic)?;
    src.seek(SeekFrom::Start(0))?;
    let ext = sniff_extension(&magic[..n]).unwrap_or_else(|| url_extension(picked));
    let tmp = TempFile::new(app, &ext)?;
    std::io::copy(&mut src, &mut std::fs::File::create(tmp.path())?)?;
    Ok(LocalFile::Copy(tmp))
}

/// Write a file to where the user chose in a save dialog: `write` fills a local file,
/// which is then copied to the chosen place when that is a URL.
pub fn save<R: Runtime, T, E: From<std::io::Error>>(
    app: &AppHandle<R>,
    target: &str,
    ext: &str,
    write: impl FnOnce(&Path) -> Result<T, E>,
) -> Result<T, E> {
    if let FilePath::Path(p) = file_path(target) {
        return write(&p);
    }
    let tmp = TempFile::new(app, ext)?;
    let out = write(tmp.path())?;
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    let mut dest = app.fs().open(file_path(target), opts)?;
    std::io::copy(&mut std::fs::File::open(tmp.path())?, &mut dest)?;
    dest.sync_all()?;
    Ok(out)
}

fn read_up_to(f: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

fn sniff_extension(magic: &[u8]) -> Option<String> {
    if magic.starts_with(b"PK\x03\x04") {
        Some("zip".into())
    } else if magic.starts_with(b"SQLite format 3\0") {
        Some("sqlite".into())
    } else {
        None
    }
}

/// The extension at the end of a URL's path, if it has a sensible one.
fn url_extension(url: &str) -> String {
    let last = url.rsplit(['/', ':']).next().unwrap_or("");
    match last.rsplit_once('.') {
        Some((_, ext))
            if (1..=8).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            ext.to_ascii_lowercase()
        }
        _ => "bin".into(),
    }
}

/// The user-facing name of a picked file, for import titles. Best effort: Android
/// `content://` URIs often end in an opaque id, in which case this returns `None`.
pub fn display_name(picked: &str) -> Option<String> {
    let last = match file_path(picked) {
        FilePath::Path(p) => p.file_name()?.to_string_lossy().into_owned(),
        FilePath::Url(u) => {
            let seg = u.path_segments()?.next_back()?.to_string();
            let decoded = crate::percent_decode(&seg);
            decoded.rsplit(['/', ':']).next()?.to_string()
        }
    };
    let (stem, ext) = last.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then_some(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_backups_and_zips() {
        assert_eq!(sniff_extension(b"PK\x03\x04rest").as_deref(), Some("zip"));
        assert_eq!(
            sniff_extension(b"SQLite format 3\0").as_deref(),
            Some("sqlite")
        );
        assert_eq!(sniff_extension(b"{\"cards\""), None);
    }

    #[test]
    fn extensions_from_urls() {
        assert_eq!(url_extension("file:///private/var/tmp/Deck.JSON"), "json");
        assert_eq!(
            url_extension("content://com.android.providers.downloads.documents/document/msf%3A42"),
            "bin"
        );
    }

    #[test]
    fn display_names() {
        assert_eq!(
            display_name("/home/me/Biology.pdf").as_deref(),
            Some("Biology.pdf")
        );
        assert_eq!(
            display_name("file:///private/var/mobile/tmp/Kanji%20N5.apkg").as_deref(),
            Some("Kanji N5.apkg")
        );
        assert_eq!(
            display_name(
                "content://com.android.externalstorage.documents/document/primary%3ADownload%2FChem.csv"
            )
            .as_deref(),
            Some("Chem.csv")
        );
        assert_eq!(
            display_name("content://com.android.providers.downloads.documents/document/msf%3A42"),
            None
        );
    }
}
