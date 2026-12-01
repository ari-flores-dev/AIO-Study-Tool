//! Content-addressed media: each file is stored once under its sha256, so the same image
//! used on many cards takes space once. Layout: `media/<first 2 hex>/<sha256>`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::{Result, StorageError};

/// Largest file accepted, to keep the collection portable. PDFs get their own pipeline in
/// milestone 4.
pub const MAX_MEDIA_BYTES: usize = 50 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct MediaStore {
    dir: PathBuf,
}

impl MediaStore {
    pub fn new(dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&dir)?;
        Ok(MediaStore { dir })
    }

    /// Store `bytes` and return (sha256, mime). Adding the same bytes twice is a no-op.
    pub fn put(&self, bytes: &[u8]) -> Result<(String, &'static str)> {
        if bytes.len() > MAX_MEDIA_BYTES {
            return Err(StorageError::MediaTooLarge(bytes.len()));
        }
        let mime = sniff_mime(bytes).ok_or(StorageError::UnsupportedMedia)?;
        let sha = hex(&Sha256::digest(bytes));
        let path = self.path_unchecked(&sha);
        if !path.exists() {
            let parent = path.parent().expect("media path has a parent");
            fs::create_dir_all(parent)?;
            // Write then rename, so a crash never leaves a half-written file under a real hash.
            let tmp = parent.join(format!(".{sha}.tmp"));
            let mut f = fs::File::create(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all()?;
            fs::rename(&tmp, &path)?;
        }
        Ok((sha, mime))
    }

    /// Where a stored file lives, or `None` if `sha` is not a valid hash or the file is
    /// missing. Validating the hash keeps a request from reaching outside the media folder.
    pub fn path(&self, sha: &str) -> Option<PathBuf> {
        if !is_sha256(sha) {
            return None;
        }
        let p = self.path_unchecked(sha);
        p.is_file().then_some(p)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path_unchecked(&self, sha: &str) -> PathBuf {
        self.dir.join(&sha[..2]).join(sha)
    }
}

pub fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Identify a file from its first bytes. Only formats every platform's webview can show or
/// play are accepted. SVG is refused on purpose: it can carry scripts.
pub fn sniff_mime(b: &[u8]) -> Option<&'static str> {
    let starts = |sig: &[u8]| b.starts_with(sig);
    let at = |off: usize, sig: &[u8]| b.len() >= off + sig.len() && &b[off..off + sig.len()] == sig;
    Some(if starts(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if starts(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if starts(b"GIF87a") || starts(b"GIF89a") {
        "image/gif"
    } else if starts(b"RIFF") && at(8, b"WEBP") {
        "image/webp"
    } else if starts(b"RIFF") && at(8, b"WAVE") {
        "audio/wav"
    } else if starts(b"BM") && b.len() > 14 {
        "image/bmp"
    } else if at(4, b"ftypavif") {
        "image/avif"
    } else if at(4, b"ftypM4A") || at(4, b"ftypmp42") || at(4, b"ftypisom") {
        "audio/mp4"
    } else if starts(b"ID3") || (b.len() > 1 && b[0] == 0xFF && b[1] & 0xE0 == 0xE0) {
        "audio/mpeg"
    } else if starts(b"OggS") {
        "audio/ogg"
    } else if starts(b"fLaC") {
        "audio/flac"
    } else if starts(&[0x1A, 0x45, 0xDF, 0xA3]) {
        "audio/webm"
    } else {
        return None;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    #[test]
    fn same_bytes_stored_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = MediaStore::new(dir.path().join("media")).unwrap();
        let (a, mime) = store.put(PNG).unwrap();
        let (b, _) = store.put(PNG).unwrap();
        assert_eq!(a, b);
        assert_eq!(mime, "image/png");
        assert!(is_sha256(&a));
        let path = store.path(&a).unwrap();
        assert_eq!(fs::read(path).unwrap(), PNG);
    }

    #[test]
    fn rejects_unknown_and_svg() {
        let dir = tempfile::tempdir().unwrap();
        let store = MediaStore::new(dir.path().to_path_buf()).unwrap();
        assert!(matches!(
            store.put(b"<svg onload=alert(1)>"),
            Err(StorageError::UnsupportedMedia)
        ));
    }

    #[test]
    fn path_refuses_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let store = MediaStore::new(dir.path().to_path_buf()).unwrap();
        assert!(store.path("../../etc/passwd").is_none());
        assert!(store.path(&"A".repeat(64)).is_none());
    }
}
