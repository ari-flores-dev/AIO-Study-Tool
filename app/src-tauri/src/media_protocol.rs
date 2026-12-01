//! Serves collection media to the webview at `media://localhost/<sha256>` (or
//! `http://media.localhost/<sha256>` on Windows and Android). The UI builds these URLs with
//! `convertFileSrc(sha, "media")`. Only files in the media folder can be reached, because
//! the path must be a sha256.
//!
//! Page images of imports still on the review screen are served at
//! `media://localhost/job/<job id>/<file>`; ids and names are checked the same way.

use std::path::PathBuf;

use tauri::http::{Request, Response, StatusCode, header};
use tauri::{Manager, Runtime, UriSchemeContext, UriSchemeResponder};

use study_storage::MediaStore;
use study_storage::jobs::{is_job_file, is_job_id};
use study_storage::media::sniff_mime;

pub struct MediaState {
    pub media: MediaStore,
    pub imports: PathBuf,
}

pub fn handle<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let state = ctx.app_handle().state::<MediaState>();
    let (store, imports) = (state.media.clone(), state.imports.clone());
    tauri::async_runtime::spawn_blocking(move || {
        responder.respond(serve(&store, &imports, &request));
    });
}

fn resolve(store: &MediaStore, imports: &std::path::Path, path: &str) -> Option<PathBuf> {
    let path = path.trim_start_matches('/');
    if let Some(rest) = path.strip_prefix("job/") {
        let (job, file) = rest.split_once('/')?;
        return (is_job_id(job) && is_job_file(file)).then(|| imports.join(job).join(file));
    }
    store.path(path)
}

fn serve(
    store: &MediaStore,
    imports: &std::path::Path,
    request: &Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    // `convertFileSrc` percent-encodes the path, slashes included.
    let path = crate::percent_decode(request.uri().path());
    let Some(bytes) = resolve(store, imports, &path).and_then(|p| std::fs::read(p).ok()) else {
        return status(StatusCode::NOT_FOUND);
    };
    let mime = sniff_mime(&bytes).unwrap_or("application/octet-stream");
    let builder = Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "max-age=31536000, immutable")
        .header("X-Content-Type-Options", "nosniff");

    // Audio players (WebKit especially) ask for byte ranges.
    let range = request
        .headers()
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| parse_range(v, bytes.len()));
    match range {
        Some((start, end)) => builder
            .status(StatusCode::PARTIAL_CONTENT)
            .header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{}", bytes.len()),
            )
            .body(bytes[start..=end].to_vec()),
        None => builder.body(bytes),
    }
    .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR))
}

fn status(code: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(code)
        .body(Vec::new())
        .expect("static response")
}

/// Parse a single `bytes=a-b`, `bytes=a-` or `bytes=-n` range into inclusive offsets.
fn parse_range(v: &str, len: usize) -> Option<(usize, usize)> {
    if len == 0 {
        return None;
    }
    let (a, b) = v
        .strip_prefix("bytes=")?
        .split(',')
        .next()?
        .split_once('-')?;
    let (start, end) = match (a.trim(), b.trim()) {
        ("", n) => {
            let n: usize = n.parse().ok()?;
            (len.saturating_sub(n), len - 1)
        }
        (a, "") => (a.parse().ok()?, len - 1),
        (a, b) => (a.parse().ok()?, b.parse::<usize>().ok()?.min(len - 1)),
    };
    (start <= end && start < len).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_paths_stay_inside_the_imports_folder() {
        let dir = tempfile::tempdir().unwrap();
        let store = MediaStore::new(dir.path().join("media")).unwrap();
        let imports = dir.path().join("imports");
        let job = "01JABCDEFGHJKMNPQRSTVWXYZ0";
        assert_eq!(
            resolve(&store, &imports, &format!("/job/{job}/page-0001.jpg")),
            Some(imports.join(job).join("page-0001.jpg"))
        );
        assert_eq!(resolve(&store, &imports, &format!("/job/{job}/../x")), None);
        assert_eq!(resolve(&store, &imports, "/job/../../etc/passwd"), None);
        assert_eq!(resolve(&store, &imports, "/job/x/y"), None);
        assert_eq!(resolve(&store, &imports, "/../secret"), None);
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=0-5000", 1000), Some((0, 999)));
        assert_eq!(parse_range("bytes=2000-", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
    }
}
