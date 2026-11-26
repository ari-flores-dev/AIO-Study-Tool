//! Opt-in crash reports. Off until the user says yes at first launch (changeable in
//! Settings). When on, a panic writes a small report to the app's log folder: app version,
//! OS, where it happened and the message with home-folder paths removed. Nothing is sent
//! anywhere yet; uploading to a self-hosted error tracker comes with the backend
//! (milestone 5) and will send only these files.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn install(dir: PathBuf, version: String, enabled: bool) {
    set_enabled(enabled);
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if ENABLED.load(Ordering::Relaxed) {
            let location = info
                .location()
                .map(|l| format!("{}:{}", l.file(), l.line()))
                .unwrap_or_default();
            let message = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_default();
            let report = format!(
                "version: {version}\nos: {} {}\nlocation: {location}\nmessage: {}\n",
                std::env::consts::OS,
                std::env::consts::ARCH,
                scrub(&message),
            );
            let _ = std::fs::create_dir_all(&dir);
            let name = format!(
                "crash-{}.txt",
                chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ")
            );
            let _ = std::fs::write(dir.join(name), report);
        }
        default_hook(info);
    }));
}

/// Remove the user's home folder (which often holds their name) and cap the length, since
/// a message could quote card text.
fn scrub(msg: &str) -> String {
    let mut out = msg.to_string();
    for var in ["HOME", "USERPROFILE"] {
        if let Ok(home) = std::env::var(var)
            && !home.is_empty()
        {
            out = out.replace(&home, "~");
        }
    }
    out.chars().take(300).collect()
}
