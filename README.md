# AIO Study Tool

A study app that brings together Anki-style spaced repetition, Quizlet-style study modes and
Duolingo-style lesson paths, for language learning and for premed and medical school.
Built with Rust and Tauri 2, for Windows, macOS and Linux first, then iOS and Android.

This is **milestone 1**: the app skeleton and spaced repetition.

![Studying an image card](docs/screenshots/study.png)

## What works now

- Decks you can create, rename, tune and delete.
- Notes with text, images and audio on either side, mixed freely. "Basic" makes one card;
  "Basic + reverse" makes two, each with its own schedule.
- Review with **FSRS** (the scheduler Anki ships) and four buttons, Again / Hard / Good / Easy,
  each showing when you'll see the card next. Keyboard: Space to show the answer, 1 to 4 to grade.
- A daily new-card limit and a target recall setting per deck. The study day rolls over at 4 AM.
- Everything in one local folder: a SQLite database plus a media folder where each file is
  stored once under its hash. Copy the folder to back up.
- Import of decks from the first prototype (JSON + SM-2), with schedules carried over to FSRS.
- A first-launch question about crash reports, off unless you say yes. No analytics, ever.

## Layout

```
Cargo.toml              Rust workspace
crates/
  core/                 domain types (decks, notes, cards, blocks); no IO
  srs/                  FSRS scheduling, pure functions
  storage/              SQLite, migrations, media store, prototype import
app/
  package.json          frontend tooling (Vite, Svelte 5, TypeScript)
  ui/                   the web UI shown in the Tauri window
  src-tauri/            the Tauri shell: commands, media:// protocol, crash reports
.github/workflows/      CI: lint and tests, then unsigned builds for all three desktops
```

No core crate depends on Tauri, so study logic is plain Rust with tests. Crates for study modes,
lessons, import and AI arrive with their milestones.

## Develop

You need Rust (stable), Node 22, and on Linux the webview libraries:

```sh
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev librsvg2-dev
```

Then:

```sh
cd app
npm install
npm run tauri dev        # run the app with hot reload
npm run tauri build      # build an installer for this OS
```

Checks (the same ones CI runs):

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
cd app && npm run check
```

## Where your data lives

The collection is in the app's data folder (shown in Settings):

| OS | Folder |
| --- | --- |
| Windows | `%APPDATA%\com.aiostudytool.app\collection` |
| macOS | `~/Library/Application Support/com.aiostudytool.app/collection` |
| Linux | `~/.local/share/com.aiostudytool.app/collection` |

## Roadmap

1. **Skeleton** (this): workspace, Tauri shell, SQLite, FSRS, text/image/audio cards.
2. Spaced repetition: review history stats, FSRS tuned to your own reviews, backups, undo.
3. Study modes: Flashcards, Learn, Write, Match, Test.
4. Import: PDF and photos with offline OCR, Anki, Quizlet and CSV.
5. AI backend: card generation, explanations and grading, subscriptions.
6. Lesson paths and starter courses.
7. Mobile release.
