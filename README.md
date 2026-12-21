# AIO Study Tool

A study app that brings together Anki-style spaced repetition, Quizlet-style study modes and
Duolingo-style lesson paths, for language learning and for premed and medical school.
Built with Rust and Tauri 2, for Windows, macOS, Linux, iOS and Android.

Milestones 1 to 5 are built: spaced repetition, study modes, import, and paid AI features
through a backend you host. Lessons and store releases on phones come next. The app already
builds for iOS and Android.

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

**Spaced repetition (milestone 2)**

- Every answer goes into a review log. Undo the last answer with U or Ctrl+Z.
- Stats per deck or for everything: today, streak, 30-day recall, card counts, 30 days of
  history and a 30-day forecast. Charts have table versions for screen readers.
- After 400 reviews, "Tune now" fits FSRS to how *you* forget. It runs on the device.
- A daily backup of the database (the last 7 are kept), manual backups, export of the whole
  collection with media to one zip, and restore from either. Restoring saves a backup first.

**Study modes (milestone 3)**

- Flashcards, Learn, Write, Match and Test, for any deck, all usable from the keyboard and with
  a screen reader. They're practice: answers are logged but don't move review dates.
- Typed answers are checked per language (set it in deck settings): accents, ß/ss, Arabic
  diacritics, kana, pinyin tone numbers or marks, small typos. "Strict" turns that off, and
  "I was right" overrides a wrong verdict.
- Cloze notes (`{{c1::answer::hint}}`).

**Import (milestone 4)**

- PDFs (read with pdf.js; scanned pages with offline OCR), photos of notes (OCR, with location
  and camera data removed), Anki `.apkg`/`.colpkg` (media, schedules and review history),
  Quizlet's exported text, and CSV/TSV with a column picker.
- Imports land on a review screen: edit, untick, add or delete cards next to the source page,
  and crop pictures from the page onto either side. Nothing is added until you save, and an
  unfinished review is kept for later.
- OCR is offline and reads printed text in every launch language: Latin script with
  [ocrs](https://github.com/robertknight/ocrs), and Chinese (simplified and traditional),
  Japanese, Korean, Arabic, Hindi and Russian with PaddleOCR's PP-OCRv5 mobile models. Both
  run on rten, a pure Rust engine, so OCR works the same on desktop, iOS and Android. Pick
  the language of scanned pages and photos on the Import screen. Handwriting waits for the
  AI milestone.
- Card text is tagged with its language, so Chinese, Japanese and Korean characters use
  the right regional glyphs and fonts, and Arabic reads right to left.

![Reviewing a PDF import](docs/screenshots/import-review.png)

**AI (milestone 5)**

- Sign in with a code sent to your email; the email itself is never stored. Studying,
  importing and everything else still works signed out and offline.
- Plans: Basic $4.99, Plus $9.99, Pro $19.99 a month (a third off yearly), and a 7-day Plus
  trial with no card that simply stops when it ends. Paid through Stripe on desktop.
- Cancel in one click in Settings, no questions; AI keeps working until the paid period ends.
- On the import review screen, "Make cards with AI" turns a page's text (never the file)
  into draft cards tagged `ai-generated`, for you to check before saving.
- While studying, "Explain with AI" and "Ask the tutor" help with the card in front of you.
- A first-use notice says what is sent and where, with the medical disclaimer.
- The backend (`backend/`) holds the OpenAI key, checks each plan's monthly limits and
  stores no study material, names, emails or IP addresses. See
  [backend/README.md](backend/README.md) for what it stores and how to deploy it.

**AI tutor and lessons from your own material**

- On the import review screen, "Study with the AI tutor" keeps a PDF or photos as study
  material (in the local collection; the import itself is unaffected). The **Tutor** tab
  lists them.
- **Pictures**: diagrams, photos and tables are found on each page as it's imported (image
  boxes from pdf.js for PDFs; for photos and scans, regions of ink that OCR didn't read as
  text), with their captions ("Figure 2. ..."). They're cut out and kept with the material;
  more can be cut by dragging over a page. Any picture can become a flashcard. On the review
  screen, found pictures are one click to crop onto a card, and AI cards can put one on
  their front.
- **Tutor chat** teaches from the material: the device picks the pages that fit each
  question (keyword search, CJK-aware), sends that text and the picture captions, and the
  tutor answers with page references and shows pictures inline. It can make a study plan.
- **Lessons**: the tutor plans a unit of short lessons from a part of the material:
  teaching slides, flashcards and multiple-choice questions, with pictures where they help.
  Lessons are played a screen at a time, scores are kept, and a lesson's cards (pictures
  included) can be saved to a deck for spaced repetition. Units can also sit on a course's
  lesson path (see Learn below).
- Only page text and captions leave the device, never files or images. Medicine keeps the
  tutor strictly to the material, and the medical disclaimer shows with science and
  medicine material.

![AI plans in Settings](docs/screenshots/ai-settings.png)

## Learn: lesson paths and starter courses

- **Courses** are Duolingo-style paths of units. Lessons open in order: the next one opens
  once the one before is passed (70% of questions right). Finishing a lesson earns XP (10,
  15 for a perfect run) and its flashcards go to the course's deck for spaced repetition.
- **Streaks** count any study day, lessons or reviews (Stats shows the same number). A
  missed day can be repaired once a week.
- **Free starter courses**, bundled and offline: a first unit for each of the 12 launch
  languages (greetings, polite phrases, numbers, the script) and a starter unit for each of
  12 premed subjects. They're versioned data files in `crates/lessons/starter/`; raising a
  course's `version` updates it for learners and keeps their progress. Quiz questions are
  made from each lesson's cards. The content is a first draft for native-speaker and
  science review before release.
- **Your own courses**: add units from a deck (lessons of 8 cards, then a question on each),
  from Tutor material, or planned by the AI from a topic ("ordering food", "cardiac
  physiology"; uses one AI lesson).
- Premed and medicine courses need the medical disclaimer acknowledged once, and show the
  short disclaimer on the course page.

![The Learn tab](docs/screenshots/learn.png)
![A course path](docs/screenshots/course-path.png)

## Layout

```
Cargo.toml              Rust workspace
crates/
  core/                 domain types (decks, notes, cards, blocks); no IO
  srs/                  FSRS scheduling, pure functions
  storage/              SQLite, migrations, media store, stats, backups, import jobs
  modes/                study modes and answer checking; no IO
  import/               Anki/CSV/Quizlet parsing, card proposals from page text, photos, OCR
                        (ocrs for Latin script, PaddleOCR models for the others)
  ai-api/               the JSON the app and the AI backend exchange, plans and limits
  lessons/              lessons, courses (lesson paths, unlocks, XP) and the starter courses
backend/                the AI backend you host: Axum + Postgres, Stripe, OpenAI (container)
app/
  package.json          frontend tooling (Vite, Svelte 5, TypeScript)
  ui/                   the web UI shown in the Tauri window
  src-tauri/            the Tauri shell: commands, media:// protocol, crash reports
.github/workflows/      CI: lint and tests, then unsigned builds for all three desktops
```

No core crate depends on Tauri, so study logic is plain Rust with tests.

## Develop

You need Rust (stable), Node 22, and on Linux the webview libraries:

```sh
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev librsvg2-dev
```

Then fetch the offline OCR models (roughly 70 MB for all scripts, checked against known
hashes; the build bundles them) and run the app:

```sh
scripts/fetch-ocr-models.sh
cd app
npm install
npm run tauri dev        # run the app with hot reload
npm run tauri build      # build an installer for this OS
```

### iOS and Android

The same app runs on phones through Tauri's mobile support. On phones the main sections move
to a tab bar at the bottom, the answer buttons sit under your thumb, tapping a card shows
the answer, and the system back button goes up a level. Files picked on a phone come back as
`content://` (Android) or `file://` (iOS) URLs, so the Rust side opens them through the fs
plugin (`app/src-tauri/src/picked.rs`) instead of `std::fs`.

Android needs Android Studio (SDK, NDK, Java 17) with `ANDROID_HOME` and `NDK_HOME` set;
iOS needs a Mac with Xcode and `xcodegen`. Then:

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android
rustup target add aarch64-apple-ios aarch64-apple-ios-sim     # on a Mac
cd app
npx tauri android init        # once; writes app/src-tauri/gen/android (not committed)
npx tauri android dev         # run on an emulator or a phone plugged in by USB
npx tauri ios init            # once, on a Mac
npx tauri ios dev
```

CI builds a debug Android APK (installable for testing) and an iOS simulator build on every
pull request. Installing on a real iPhone, and store releases, need an Apple Developer
account and a Play Console upload key.

Checks (the same ones CI runs):

```sh
TEST_DATABASE_URL=postgres://... cargo test --workspace   # backend API tests need Postgres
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
| Android, iOS | Inside the app's private storage; use Settings > Export collection to copy it out |

## Roadmap

1. **Skeleton** (done): workspace, Tauri shell, SQLite, FSRS, text/image/audio cards.
2. **Spaced repetition** (done): review history stats, FSRS tuned to your own reviews, backups, undo.
3. **Study modes** (done): Flashcards, Learn, Write, Match, Test.
4. **Import** (done): PDF and photos with offline OCR, Anki, Quizlet and CSV.
5. **AI** (done): hosted backend, sign-in, Basic/Plus/Pro with Stripe, trial, card generation, explanations, tutor.
6. Lesson paths and starter courses (units of AI lessons from your material are in).
7. Mobile release (the app already builds for iOS and Android; store release needs signing).
