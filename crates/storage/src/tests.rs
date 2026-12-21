use super::*;
use study_core::{BASIC, BASIC_REVERSE, DAY, HOUR};

const T0: Millis = 1_800_000_000_000;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

fn window(now: Millis) -> DayWindow {
    let day_start = now - now.rem_euclid(DAY);
    DayWindow {
        now,
        day_start,
        day_end: day_start + DAY,
    }
}

fn fields(front: &str, back: &str) -> Fields {
    let mut f = Fields::new();
    f.insert("Front".into(), vec![Block::text(front)]);
    f.insert("Back".into(), vec![Block::text(back)]);
    f
}

fn open() -> (tempfile::TempDir, Collection) {
    let dir = tempfile::tempdir().unwrap();
    let col = Collection::open(&dir.path().join("collection")).unwrap();
    (dir, col)
}

#[test]
fn reopening_keeps_data_and_does_not_rerun_migrations() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c");
    let deck_id = {
        let col = Collection::open(&path).unwrap();
        col.create_deck("Spanish", T0).unwrap().id
    };
    let col = Collection::open(&path).unwrap();
    assert_eq!(col.deck(&deck_id).unwrap().name, "Spanish");
    assert_eq!(col.note_types().unwrap().len(), 3);
}

#[test]
fn deck_crud() {
    let (_d, mut col) = open();
    assert!(matches!(
        col.create_deck("  ", T0),
        Err(StorageError::EmptyName)
    ));
    let deck = col.create_deck(" Biochem ", T0).unwrap();
    assert_eq!(deck.name, "Biochem");
    let settings = DeckSettings {
        desired_retention: 2.0,
        new_per_day: 5,
        ..Default::default()
    };
    let deck = col
        .update_deck(&deck.id, "Biochemistry", "enzymes", settings, T0 + 1)
        .unwrap();
    assert_eq!(deck.name, "Biochemistry");
    assert_eq!(deck.settings.desired_retention, 0.99);
    col.add_note(&deck.id, BASIC, fields("a", "b"), vec![], None, T0)
        .unwrap();
    col.delete_deck(&deck.id, T0 + 2).unwrap();
    assert!(col.decks().unwrap().is_empty());
    assert!(col.search_notes("a", 10).unwrap().is_empty());
}

#[test]
fn reverse_note_makes_two_cards_and_editing_keeps_history() {
    let (_d, mut col) = open();
    let deck = col.create_deck("Spanish", T0).unwrap();
    let note = col
        .add_note(
            &deck.id,
            BASIC_REVERSE,
            fields("perro", "dog"),
            vec![],
            None,
            T0,
        )
        .unwrap();
    let cards = col.cards_of_note(&note.id).unwrap();
    assert_eq!(cards.len(), 2);

    // Review the reverse card, then blank the back: it hides but keeps its schedule.
    col.answer_card(&cards[1].id, Rating::Good, T0, 1000)
        .unwrap();
    col.update_note(&note.id, fields("perro", ""), vec![], T0 + 1)
        .unwrap();
    assert_eq!(col.cards_of_note(&note.id).unwrap().len(), 1);
    col.update_note(&note.id, fields("perro", "dog!"), vec![], T0 + 2)
        .unwrap();
    let cards = col.cards_of_note(&note.id).unwrap();
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[1].schedule.reps, 1);
}

#[test]
fn rejects_empty_notes_unknown_fields_and_missing_media() {
    let (_d, mut col) = open();
    let deck = col.create_deck("D", T0).unwrap();
    assert!(matches!(
        col.add_note(&deck.id, BASIC, fields(" ", "b"), vec![], None, T0),
        Err(StorageError::EmptyNote)
    ));
    let mut f = fields("a", "b");
    f.insert("Extra".into(), vec![]);
    assert!(matches!(
        col.add_note(&deck.id, BASIC, f, vec![], None, T0),
        Err(StorageError::UnknownField(_))
    ));
    let mut f = fields("a", "b");
    f.insert(
        "Back".into(),
        vec![Block::Image {
            media: "0".repeat(64),
            alt: None,
            crop: None,
        }],
    );
    assert!(matches!(
        col.add_note(&deck.id, BASIC, f, vec![], None, T0),
        Err(StorageError::UnknownMedia(_))
    ));
}

#[test]
fn image_cards_round_trip() {
    let (_d, mut col) = open();
    let deck = col.create_deck("Anatomy", T0).unwrap();
    let media = col.add_media(PNG, Some("heart.png"), T0).unwrap();
    assert_eq!(media.mime, "image/png");
    assert!(col.media_path(&media.sha256).unwrap().is_file());
    let mut f = Fields::new();
    f.insert(
        "Front".into(),
        vec![Block::Image {
            media: media.sha256.clone(),
            alt: Some("heart chambers".into()),
            crop: None,
        }],
    );
    f.insert("Back".into(), vec![Block::text("left ventricle")]);
    let note = col.add_note(&deck.id, BASIC, f, vec![], None, T0).unwrap();
    assert_eq!(col.note(&note.id).unwrap(), note);
    // Alt text is searchable.
    assert_eq!(col.search_notes("chamb", 5).unwrap().len(), 1);
}

#[test]
fn search_ignores_accents_and_case() {
    let (_d, mut col) = open();
    let deck = col.create_deck("French", T0).unwrap();
    col.add_note(
        &deck.id,
        BASIC,
        fields("Élève", "student"),
        vec!["school".into()],
        None,
        T0,
    )
    .unwrap();
    col.add_note(&deck.id, BASIC, fields("chat", "cat"), vec![], None, T0)
        .unwrap();
    assert_eq!(col.search_notes("eleve", 10).unwrap().len(), 1);
    assert_eq!(col.search_notes("SCHOOL", 10).unwrap().len(), 1);
    assert_eq!(col.search_notes("\"odd quotes", 10).unwrap().len(), 0);
}

#[test]
fn study_queue_respects_new_limit_and_order() {
    let (_d, mut col) = open();
    let deck = col.create_deck("D", T0).unwrap();
    col.update_deck(
        &deck.id,
        "D",
        "",
        DeckSettings {
            desired_retention: 0.9,
            new_per_day: 2,
            ..Default::default()
        },
        T0,
    )
    .unwrap();
    for i in 0..3 {
        col.add_note(
            &deck.id,
            BASIC,
            fields(&format!("q{i}"), "a"),
            vec![],
            None,
            T0 + i,
        )
        .unwrap();
    }
    let w = window(T0 + HOUR);
    let s = &col.deck_summaries(w).unwrap()[0];
    assert_eq!((s.total_cards, s.new_today, s.review), (3, 2, 0));

    // Oldest new card first, with four distinct button previews.
    let first = col.next_card(Some(&deck.id), w).unwrap().unwrap();
    assert_eq!(first.front, vec![Block::text("q0")]);
    assert_eq!(first.buttons.len(), 4);

    // Again keeps it in learning; it comes back after the second new card.
    col.answer_card(&first.card.id, Rating::Again, w.now, 2000)
        .unwrap();
    let second = col.next_card(Some(&deck.id), w).unwrap().unwrap();
    assert_eq!(second.front, vec![Block::text("q1")]);
    col.answer_card(&second.card.id, Rating::Good, w.now, 2000)
        .unwrap();

    // Daily limit of 2 reached: only the learning card is left, shown ahead of time.
    let s = &col.deck_summaries(w).unwrap()[0];
    assert_eq!((s.new_today, s.learning), (0, 1));
    let third = col.next_card(Some(&deck.id), w).unwrap().unwrap();
    assert_eq!(third.card.id, first.card.id);
    col.answer_card(&third.card.id, Rating::Good, w.now + 5 * MINUTE, 2000)
        .unwrap();
    assert!(col.next_card(Some(&deck.id), w).unwrap().is_none());

    // Next day: the third new card is available again.
    let tomorrow = window(w.day_end + HOUR);
    assert_eq!(col.deck_summaries(tomorrow).unwrap()[0].new_today, 1);
    assert_eq!(col.review_count(&first.card.id).unwrap(), 2);
}

#[test]
fn reviews_due_today_come_before_new_cards() {
    let (_d, mut col) = open();
    let deck = col.create_deck("D", T0).unwrap();
    let a = col
        .add_note(&deck.id, BASIC, fields("a", "1"), vec![], None, T0)
        .unwrap();
    let card = col.cards_of_note(&a.id).unwrap().remove(0);
    let s = col.answer_card(&card.id, Rating::Good, T0, 0).unwrap();
    col.add_note(&deck.id, BASIC, fields("b", "2"), vec![], None, T0)
        .unwrap();
    let w = window(s.due + HOUR);
    let next = col.next_card(None, w).unwrap().unwrap();
    assert_eq!(next.card.id, card.id);
    assert_eq!(col.deck_summaries(w).unwrap()[0].review, 1);
}

#[test]
fn settings_round_trip() {
    let (_d, col) = open();
    assert_eq!(col.setting("crash_reports").unwrap(), None);
    col.set_setting("crash_reports", "off").unwrap();
    col.set_setting("crash_reports", "on").unwrap();
    assert_eq!(col.setting("crash_reports").unwrap().as_deref(), Some("on"));
}

#[test]
fn imports_prototype_deck() {
    let (dir, mut col) = open();
    let deck_dir = dir.path().join("old");
    std::fs::create_dir_all(deck_dir.join("images")).unwrap();
    std::fs::write(deck_dir.join("images/cat.png"), PNG).unwrap();
    let today = T0 / DAY;
    let json = format!(
        r#"{{"name":"Spanish basics","cards":[
          {{"id":1,"front":{{"kind":"text","text":"hola"}},"back":{{"kind":"text","text":"hello"}},
            "schedule":{{"ease":2.5,"interval_days":6,"reps":2,"lapses":0,"due_day":{due}}}}},
          {{"id":2,"front":{{"kind":"text","text":"gato"}},"back":{{"kind":"image","path":"images/cat.png","caption":"a cat"}},
            "schedule":{{"ease":2.5,"interval_days":0,"reps":0,"lapses":0,"due_day":-9223372036854775808}}}},
          {{"id":3,"front":{{"kind":"image","path":"images/dog.png","caption":null}},"back":{{"kind":"text","text":"perro"}}}}
        ]}}"#,
        due = today + 2
    );
    let path = deck_dir.join("deck.json");
    std::fs::write(&path, json).unwrap();

    let report = col.import_prototype_deck(&path, T0).unwrap();
    assert_eq!(report.deck_name, "Spanish basics");
    assert_eq!(report.notes, 3);
    assert_eq!(report.missing_images, vec!["images/dog.png".to_string()]);

    let notes = col.notes_in_deck(&report.deck_id).unwrap();
    let hola = notes
        .iter()
        .find(|n| n.fields["Front"] == vec![Block::text("hola")])
        .unwrap();
    let card = &col.cards_of_note(&hola.id).unwrap()[0];
    assert_eq!(card.schedule.state, CardState::Review);
    assert_eq!(card.schedule.due, (today + 2) * DAY);
    assert!(card.schedule.memory.is_some());

    let gato = notes
        .iter()
        .find(|n| n.fields["Front"] == vec![Block::text("gato")])
        .unwrap();
    assert!(matches!(&gato.fields["Back"][0], Block::Image { alt: Some(a), .. } if a == "a cat"));
    assert_eq!(
        col.cards_of_note(&gato.id).unwrap()[0].schedule.state,
        CardState::New
    );
}

// ---- milestone 2: undo, stats, tuning, backups -------------------------------------------

#[test]
fn undo_restores_the_previous_schedule() {
    let (_d, mut col) = open();
    let deck = col.create_deck("D", T0).unwrap();
    let note = col
        .add_note(&deck.id, BASIC, fields("a", "b"), vec![], None, T0)
        .unwrap();
    let card = col.cards_of_note(&note.id).unwrap().remove(0);
    let first = col.answer_card(&card.id, Rating::Good, T0, 0).unwrap();
    let second = col
        .answer_card(&card.id, Rating::Again, first.due, 0)
        .unwrap();
    assert_eq!(second.lapses, 1);
    assert_eq!(
        col.undo_last_review(first.due).unwrap(),
        Some(card.id.clone())
    );
    assert_eq!(col.card(&card.id).unwrap().schedule, first);
    assert_eq!(col.review_count(&card.id).unwrap(), 1);
    col.undo_last_review(T0).unwrap();
    assert_eq!(col.card(&card.id).unwrap().schedule.state, CardState::New);
    assert_eq!(col.card(&card.id).unwrap().schedule.reps, 0);
    assert_eq!(col.undo_last_review(T0).unwrap(), None);
}

#[test]
fn stats_count_reviews_retention_streak_and_forecast() {
    let (_d, mut col) = open();
    let deck = col.create_deck("D", T0).unwrap();
    let w = window(T0);
    let mut ids = Vec::new();
    for i in 0..30 {
        let n = col
            .add_note(
                &deck.id,
                BASIC,
                fields(&format!("q{i}"), "a"),
                vec![],
                None,
                T0 - 3 * DAY,
            )
            .unwrap();
        ids.push(col.cards_of_note(&n.id).unwrap()[0].id.clone());
    }
    // Two days ago and today: learn 25 cards; yesterday nothing.
    for id in &ids[..10] {
        col.answer_card(id, Rating::Good, w.day_start - 2 * DAY + HOUR, 6_000)
            .unwrap();
    }
    for id in &ids[10..25] {
        col.answer_card(id, Rating::Good, w.now, 6_000).unwrap();
    }
    // A study-mode answer is logged but doesn't count as a review.
    col.record_study_answers("learn", &[(ids[29].clone(), true)], w.now)
        .unwrap();
    let s = col.stats(Some(&deck.id), w).unwrap();
    assert_eq!(s.today.reviews, 15);
    assert!((s.today.minutes - 1.5).abs() < 0.01);
    assert_eq!(s.history.len(), 30);
    assert_eq!(s.history[27].reviews, 10);
    assert_eq!(s.new_cards, 5);
    assert_eq!(s.young_cards, 25);
    assert_eq!(s.total_reviews, 25);
    assert_eq!(s.mode_answers, 1);
    assert_eq!(s.streak, 1, "yesterday was missed");
    assert!(s.retention.is_none(), "no review-state answers yet");
    assert_eq!(s.forecast.iter().sum::<u32>(), 25);
    assert!(!s.tuned);
    // The study-mode answer left the card new and didn't use up the new-card quota.
    assert_eq!(col.card(&ids[29]).unwrap().schedule.state, CardState::New);
    let all = col.stats(None, w).unwrap();
    assert_eq!(all.total_reviews, 25);
}

#[test]
fn tuning_waits_for_enough_reviews() {
    let (_d, mut col) = open();
    let r = col.tune_fsrs(T0).unwrap();
    assert!(!r.applied);
    assert_eq!(r.needed, study_srs::MIN_REVIEWS_TO_TUNE as u32);
}

#[test]
fn tuning_applies_and_resets() {
    let (_d, mut col) = open();
    let deck = col.create_deck("D", T0).unwrap();
    let mut seed: u64 = 99;
    let mut rand = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % 100
    };
    for i in 0..80 {
        let n = col
            .add_note(
                &deck.id,
                BASIC,
                fields(&format!("q{i}"), "a"),
                vec![],
                None,
                T0,
            )
            .unwrap();
        let id = col.cards_of_note(&n.id).unwrap()[0].id.clone();
        let mut now = T0 + i * MINUTE;
        for _ in 0..7 {
            let rating = if rand() < 90 {
                Rating::Good
            } else {
                Rating::Again
            };
            let s = col.answer_card(&id, rating, now, 3000).unwrap();
            now = s.due;
        }
    }
    let r = col.tune_fsrs(T0).unwrap();
    assert!(r.applied, "{r:?}");
    assert_eq!(r.cards_updated, 80);
    assert!(col.setting(FSRS_PARAMS_SETTING).unwrap().is_some());
    let w = window(T0 + 3000 * DAY);
    assert!(
        col.next_card(None, w).unwrap().is_some(),
        "tuned scheduler still works"
    );
    col.reset_fsrs(T0).unwrap();
    assert!(col.setting(FSRS_PARAMS_SETTING).unwrap().is_none());
}

#[test]
fn daily_backups_roll_and_restore_undoes_changes() {
    let (_d, mut col) = open();
    let deck = col.create_deck("Kept", T0).unwrap();
    let made = col.daily_backup("2026-11-01", "2026-11-01_080000").unwrap();
    assert!(made.is_some());
    assert!(
        col.daily_backup("2026-11-01", "2026-11-01_090000")
            .unwrap()
            .is_none()
    );
    for day in 2..=10 {
        col.daily_backup(
            &format!("2026-11-{day:02}"),
            &format!("2026-11-{day:02}_080000"),
        )
        .unwrap();
    }
    let daily: Vec<_> = col
        .list_backups()
        .unwrap()
        .into_iter()
        .filter(|b| b.kind == "daily")
        .collect();
    assert_eq!(daily.len(), backup::KEEP_DAILY);
    assert!(daily.iter().all(|b| b.name.as_str() > "daily-2026-11-03"));

    let path = std::path::PathBuf::from(&daily[0].path);
    col.delete_deck(&deck.id, T0).unwrap();
    col.create_deck("Made after backup", T0).unwrap();
    let safety = col.restore(&path, "2026-11-11_080000").unwrap();
    assert_eq!(safety.kind, "before-restore");
    let names: Vec<String> = col.decks().unwrap().into_iter().map(|d| d.name).collect();
    assert_eq!(names, vec!["Kept"]);
    // And the restore can itself be undone.
    col.restore(std::path::Path::new(&safety.path), "2026-11-11_080001")
        .unwrap();
    let names: Vec<String> = col.decks().unwrap().into_iter().map(|d| d.name).collect();
    assert_eq!(names, vec!["Made after backup"]);
}

#[test]
fn export_zip_round_trips_with_media() {
    let dir = tempfile::tempdir().unwrap();
    let mut col = Collection::open(&dir.path().join("a")).unwrap();
    let deck = col.create_deck("Pics", T0).unwrap();
    let m = col.add_media(PNG, Some("x.png"), T0).unwrap();
    let mut f = Fields::new();
    f.insert(
        "Front".into(),
        vec![Block::Image {
            media: m.sha256.clone(),
            alt: None,
            crop: None,
        }],
    );
    col.add_note(&deck.id, BASIC, f, vec![], None, T0).unwrap();
    let zip_path = dir.path().join("export.zip");
    let size = col.export_zip(&zip_path, "s1").unwrap();
    assert!(size > 0);

    let mut other = Collection::open(&dir.path().join("b")).unwrap();
    other.restore(&zip_path, "s2").unwrap();
    assert_eq!(other.decks().unwrap()[0].name, "Pics");
    assert!(other.media_path(&m.sha256).is_some());
    assert!(other.media_info(&m.sha256).unwrap().is_some());
}

#[test]
fn restore_refuses_other_files() {
    let (d, mut col) = open();
    let bogus = d.path().join("notes.sqlite");
    std::fs::write(&bogus, b"hello").unwrap();
    assert!(matches!(
        col.restore(&bogus, "x"),
        Err(StorageError::NotABackup)
    ));
    assert!(
        col.list_backups().unwrap().is_empty(),
        "no safety copy for a refused file"
    );
}

// ---- milestone 3: study modes --------------------------------------------------------------

#[test]
fn study_items_use_one_card_per_note_and_each_cloze() {
    let (_d, mut col) = open();
    let mut deck = col.create_deck("D", T0).unwrap();
    deck.settings.language = Some(study_core::Language::Spanish);
    col.update_deck(&deck.id, "D", "", deck.settings, T0)
        .unwrap();
    col.add_note(
        &deck.id,
        BASIC_REVERSE,
        fields("perro", "dog"),
        vec![],
        None,
        T0,
    )
    .unwrap();
    let mut f = Fields::new();
    f.insert(
        "Text".into(),
        vec![Block::text("{{c1::ATP}} and {{c3::NADH}}")],
    );
    col.add_note(&deck.id, study_core::CLOZE, f, vec![], None, T0)
        .unwrap();
    let (items, rules) = col.study_items(&deck.id).unwrap();
    assert_eq!(rules.language, Some(study_core::Language::Spanish));
    let answers: Vec<&str> = items.iter().map(|i| i.answer_text.as_str()).collect();
    assert_eq!(answers, vec!["dog", "ATP", "NADH"]);
    assert_eq!(items[1].prompt, vec![Block::text("[...] and NADH")]);
}

#[test]
fn cloze_edits_hide_and_restore_cards() {
    let (_d, mut col) = open();
    let deck = col.create_deck("D", T0).unwrap();
    let cloze = |t: &str| {
        let mut f = Fields::new();
        f.insert("Text".into(), vec![Block::text(t)]);
        f
    };
    let note = col
        .add_note(
            &deck.id,
            study_core::CLOZE,
            cloze("{{c1::a}} {{c5::b}}"),
            vec![],
            None,
            T0,
        )
        .unwrap();
    let ords = |col: &Collection| {
        col.cards_of_note(&note.id)
            .unwrap()
            .iter()
            .map(|c| c.template_ord)
            .collect::<Vec<_>>()
    };
    assert_eq!(ords(&col), vec![0, 4]);
    col.update_note(&note.id, cloze("{{c1::a}} b"), vec![], T0)
        .unwrap();
    assert_eq!(ords(&col), vec![0]);
    col.update_note(&note.id, cloze("{{c1::a}} {{c5::b}} {{c2::c}}"), vec![], T0)
        .unwrap();
    assert_eq!(ords(&col), vec![0, 1, 4]);
}

// ---- milestone 4: imports ------------------------------------------------------------------

#[test]
fn import_jobs_round_trip_and_drafts_become_notes() {
    let (_d, mut col) = open();
    let deck = col.create_deck("D", T0).unwrap();
    let mut job = col.create_import_job("csv", "cards.csv", T0).unwrap();
    let dir = col.job_dir(&job.id).unwrap();
    std::fs::write(dir.join("source.csv"), "a,b").unwrap();
    job.data.drafts = vec![
        Draft::text("perro", "dog"),
        Draft::text("gato", "cat"),
        Draft {
            include: false,
            ..Draft::text("skip", "me")
        },
        Draft::text("", "no front"),
    ];
    job.data.drafts[0].tags = vec!["animals".into()];
    job.data.drafts[0].source = Some("csv:cards.csv".into());
    job.status = "ready".into();
    col.save_import_job(&job, T0 + 1).unwrap();
    let list = col.import_jobs().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].drafts, 4);
    let loaded = col.import_job(&job.id).unwrap();
    assert_eq!(
        loaded,
        ImportJob {
            updated_at: T0 + 1,
            ..job.clone()
        }
    );

    let n = col
        .add_drafts(&deck.id, BASIC_REVERSE, &loaded.data.drafts, T0)
        .unwrap();
    assert_eq!(n, 2);
    let notes = col.notes_in_deck(&deck.id).unwrap();
    assert_eq!(notes.len(), 2);
    let perro = notes.iter().find(|n| n.tags == vec!["animals"]).unwrap();
    assert_eq!(perro.source_ref.as_deref(), Some("csv:cards.csv"));
    assert_eq!(col.cards_of_note(&perro.id).unwrap().len(), 2);

    col.delete_import_job(&job.id).unwrap();
    assert!(col.import_jobs().unwrap().is_empty());
    assert!(!dir.exists());
    assert!(col.job_file(&job.id, "../x").is_none());
    assert!(col.job_file("../../etc", "passwd").is_none());
}

fn anki_package() -> study_import::anki::AnkiPackage {
    use study_import::anki::*;
    let crt = 1_700_000_000;
    let mut media = std::collections::HashMap::new();
    media.insert("heart.png".to_string(), PNG.to_vec());
    AnkiPackage {
        created_secs: crt,
        decks: vec![AnkiDeck {
            id: 5,
            name: "Medicine::Cardio".into(),
        }],
        notetypes: vec![
            AnkiNotetype {
                id: 1,
                name: "Basic (and reversed card)".into(),
                cloze: false,
                fields: vec!["Front".into(), "Back".into()],
                templates: vec![
                    AnkiTemplate {
                        name: "Card 1".into(),
                        qfmt: "{{Front}}".into(),
                        afmt: "{{FrontSide}}<hr>{{Back}}".into(),
                    },
                    AnkiTemplate {
                        name: "Card 2".into(),
                        qfmt: "{{Back}}".into(),
                        afmt: "{{FrontSide}}<hr>{{Front}}".into(),
                    },
                ],
            },
            AnkiNotetype {
                id: 2,
                name: "Cloze".into(),
                cloze: true,
                fields: vec!["Text".into(), "Extra".into()],
                templates: vec![AnkiTemplate {
                    name: "Cloze".into(),
                    qfmt: "{{cloze:Text}}".into(),
                    afmt: "{{cloze:Text}}{{Extra}}".into(),
                }],
            },
        ],
        notes: vec![
            AnkiNote {
                id: 10,
                guid: "g1".into(),
                notetype_id: 1,
                fields: vec![
                    "Heart <b>chambers</b>".into(),
                    "<img src=\"heart.png\">four [sound:lub.mp3]".into(),
                ],
                tags: vec!["cardio".into()],
            },
            AnkiNote {
                id: 11,
                guid: "g2".into(),
                notetype_id: 2,
                fields: vec!["{{c1::SA node}} sets the {{c2::pace}}".into(), "".into()],
                tags: vec![],
            },
        ],
        cards: vec![
            AnkiCard {
                id: 100,
                note_id: 10,
                deck_id: 5,
                ord: 0,
                ctype: 2,
                queue: 2,
                due: 30,
                interval_days: 12,
                factor: 2500,
                reps: 3,
                lapses: 0,
                fsrs: Some((12.5, 4.2)),
            },
            AnkiCard {
                id: 101,
                note_id: 10,
                deck_id: 5,
                ord: 1,
                ctype: 0,
                queue: 0,
                due: 2,
                interval_days: 0,
                factor: 0,
                reps: 0,
                lapses: 0,
                fsrs: None,
            },
            AnkiCard {
                id: 102,
                note_id: 11,
                deck_id: 5,
                ord: 1,
                ctype: 2,
                queue: 2,
                due: 31,
                interval_days: 5,
                factor: 2300,
                reps: 2,
                lapses: 1,
                fsrs: None,
            },
        ],
        reviews: vec![
            AnkiReview {
                card_id: 102,
                at: crt * 1000,
                ease: 3,
                kind: 0,
                taken_ms: 4000,
            },
            AnkiReview {
                card_id: 102,
                at: crt * 1000 + 3 * DAY,
                ease: 1,
                kind: 1,
                taken_ms: 9000,
            },
        ],
        media,
    }
}

#[test]
fn anki_import_keeps_schedules_media_and_history() {
    let (_d, mut col) = open();
    let pkg = anki_package();
    let r = col.import_anki(&pkg, T0).unwrap();
    assert_eq!(r.decks, vec!["Medicine::Cardio"]);
    assert_eq!(r.notes, 2);
    assert_eq!(r.cards, 3);
    assert_eq!(r.scheduled, 2);
    assert_eq!(r.reviews, 2);
    assert_eq!(r.media, 1);
    assert_eq!(r.missing_media, vec!["lub.mp3"]);

    let deck = &col.decks().unwrap()[0];
    let notes = col.notes_in_deck(&deck.id).unwrap();
    let heart = notes.iter().find(|n| n.tags == vec!["cardio"]).unwrap();
    assert_eq!(heart.source_ref.as_deref(), Some("anki:g1"));
    assert_eq!(heart.fields["Front"], vec![Block::text("Heart chambers")]);
    let back = &heart.fields["Back"];
    assert!(matches!(&back[0], Block::Image { .. }));
    assert_eq!(back[1], Block::text("four"));
    assert_eq!(back[2], Block::text("[sound not imported: lub.mp3]"));

    let cards = col.cards_of_note(&heart.id).unwrap();
    let s = cards[0].schedule;
    assert_eq!(s.state, CardState::Review);
    assert_eq!(s.due, (1_700_000_000 + 30 * 86_400) * 1000);
    assert_eq!(s.memory.unwrap().stability, 12.5);
    assert_eq!(cards[1].schedule.state, CardState::New);

    // The cloze note kept its card numbers and got memory from its history.
    let cloze = notes
        .iter()
        .find(|n| n.source_ref.as_deref() == Some("anki:g2"))
        .unwrap();
    let cc = col.cards_of_note(&cloze.id).unwrap();
    assert_eq!(
        cc.iter().map(|c| c.template_ord).collect::<Vec<_>>(),
        vec![0, 1]
    );
    let pace = cc.iter().find(|c| c.template_ord == 1).unwrap();
    assert_eq!(pace.schedule.state, CardState::Review);
    assert_eq!(pace.schedule.lapses, 1);
    assert!(pace.schedule.memory.is_some());
    assert_eq!(col.review_count(&pace.id).unwrap(), 2);

    // Importing again adds nothing.
    let again = col.import_anki(&pkg, T0).unwrap();
    assert_eq!(again.notes, 0);
    assert_eq!(again.duplicates, 2);
}

#[test]
fn materials_keep_pages_pictures_and_lessons() {
    use crate::jobs::ImportPage;
    use study_ai_api::{LessonPlan, PlannedLesson, PlannedStep, Subject};
    use study_core::{Crop, Language};
    use study_import::figures::FoundFigure;

    let (_d, col) = open();
    let photo = study_import::photo::to_jpeg(&image::DynamicImage::new_rgb8(400, 300)).unwrap();
    let crop = Crop {
        x: 0.25,
        y: 0.0,
        w: 0.5,
        h: 0.5,
    };
    let found = |caption: &str| FoundFigure {
        crop,
        caption: caption.into(),
    };

    // A photo import: the picture on it is cut out right away.
    let mut job = col.create_import_job("photos", "Notes", T0).unwrap();
    std::fs::write(col.job_dir(&job.id).unwrap().join("page-0001.jpg"), &photo).unwrap();
    job.data.pages.push(ImportPage {
        number: 1,
        image: Some("page-0001.jpg".into()),
        text: "Mitosis has four phases.".into(),
        ocr: true,
        figures: vec![found("Figure 1. Mitosis")],
    });
    col.save_import_job(&job, T0).unwrap();
    let (m, pending) = col
        .material_from_job(&job.id, Subject::Science, Some(Language::English), T0)
        .unwrap();
    assert!(pending.is_empty());
    assert_eq!(m.data.pages[0].label, "Photo 1");
    assert!(m.data.pages[0].image.is_some());
    let figs = col.figures(&m.id).unwrap();
    assert_eq!(figs.len(), 1);
    assert_eq!((figs[0].ref_id().as_str(), figs[0].page), ("f1", Some(1)));
    let cut = std::fs::read(col.media_store().path(&figs[0].media).unwrap()).unwrap();
    let img = study_import::photo::load(&cut).unwrap();
    assert_eq!((img.width(), img.height()), (200, 150));
    // The material outlives the import.
    col.delete_import_job(&job.id).unwrap();
    let again = col.material(&m.id).unwrap();
    assert_eq!(again.subject, Subject::Science);
    assert_eq!(again.language, Some(Language::English));

    // A PDF import: pictures on text pages wait for the app to draw them.
    let mut job = col.create_import_job("pdf", "Bio.pdf", T0).unwrap();
    std::fs::write(
        col.job_dir(&job.id).unwrap().join("source.pdf"),
        b"%PDF-1.7",
    )
    .unwrap();
    job.data.source_file = Some("source.pdf".into());
    job.data.pages.push(ImportPage {
        number: 3,
        image: None,
        text: "The Krebs cycle.".into(),
        ocr: false,
        figures: vec![found("Figure 3. Krebs cycle")],
    });
    col.save_import_job(&job, T0).unwrap();
    let (pdf, pending) = col
        .material_from_job(&job.id, Subject::General, None, T0 + 1)
        .unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].page, 3);
    assert_eq!(pdf.data.source_file.as_deref(), Some("source.pdf"));
    assert!(col.material_file(&pdf.id, "source.pdf").unwrap().is_file());
    assert!(col.material_file(&pdf.id, "../x").is_none());
    let f = col
        .add_figure(&pdf.id, Some(3), &photo, " Figure 3. Krebs cycle ", T0 + 2)
        .unwrap();
    assert_eq!(f.caption, "Figure 3. Krebs cycle");
    col.set_figure_caption(&f.id, "Krebs", T0 + 3).unwrap();
    let f2 = col.add_figure(&pdf.id, None, &photo, "", T0 + 3).unwrap();
    col.delete_figure(&f.id, T0 + 4).unwrap();
    let f3 = col.add_figure(&pdf.id, None, &photo, "", T0 + 5).unwrap();
    assert_eq!((f2.number, f3.number), (2, 3), "numbers aren't reused");
    assert_eq!(col.figures(&pdf.id).unwrap().len(), 2);

    let list = col.materials().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].name, "Bio.pdf");
    assert_eq!(list[1].figures, 1);

    // Lessons made from the material, with its picture.
    let plan = LessonPlan {
        title: "Cells".into(),
        summary: String::new(),
        lessons: vec![PlannedLesson {
            title: "Mitosis".into(),
            objectives: vec![],
            steps: vec![PlannedStep::Card {
                front: "Name the phase".into(),
                back: "Metaphase".into(),
                figure: Some("f1".into()),
            }],
        }],
    };
    let pics = crate::materials::pictures_by_ref(&figs);
    let mut unit = study_lessons::Unit::from_plan(&plan, &pics, m.subject, m.language, T0);
    unit.material_id = Some(m.id.clone());
    col.save_unit(&unit).unwrap();
    let lesson = unit.lessons[0].id.clone();
    unit.complete(&lesson, Some(1.0), T0 + 9);
    col.save_unit(&unit).unwrap();
    assert_eq!(col.unit(&unit.id).unwrap().done(), 1);
    assert_eq!(col.units(Some(&m.id)).unwrap().len(), 1);
    assert_eq!(col.units(None).unwrap().len(), 1);
    assert_eq!(col.materials().unwrap()[1].units, 1);
    let (front, _) = &unit.cards(None)[0];
    assert!(matches!(&front[0], Block::Image { media, .. } if *media == figs[0].media));

    // Deleting the material takes its pictures and lessons, not the media saved on cards.
    col.delete_material(&m.id, T0 + 10).unwrap();
    assert!(col.material(&m.id).is_err());
    assert!(col.units(None).unwrap().is_empty());
    assert!(col.figures(&m.id).unwrap().is_empty());
    assert!(col.media_store().path(&figs[0].media).is_some());
    col.delete_material(&pdf.id, T0 + 10).unwrap();
    assert!(!col.materials_dir().join(&pdf.id).exists());
}

#[test]
fn starter_courses_install_update_and_keep_progress() {
    let (_d, col) = open();
    let s = study_lessons::starter::find("es").unwrap();
    let c = col.install_starter(s, T0).unwrap();
    assert_eq!(
        col.install_starter(s, T0 + 1).unwrap().id,
        c.id,
        "installed once"
    );
    let units = col.course_units(&c).unwrap();
    assert_eq!(units.len(), s.units.len());
    let (u, l) = study_lessons::path::next_lesson(&units).unwrap();
    let mut unit = u.clone();
    let lesson = l.id.clone();
    unit.complete(&lesson, Some(1.0), T0 + 2);
    col.save_unit(&unit).unwrap();

    // A newer bundled version rebuilds the units; progress and the learner's own units stay.
    let mut c = col.course(&c.id).unwrap();
    c.starter.as_mut().unwrap().version = 0;
    c.add_unit("mine", T0);
    col.save_course(&c).unwrap();
    assert_eq!(col.update_starters(T0 + 3).unwrap(), 1);
    assert_eq!(col.update_starters(T0 + 4).unwrap(), 0);
    let c = col.course(&c.id).unwrap();
    assert_eq!(c.starter.as_ref().unwrap().version, s.version);
    assert_eq!(c.units.last().unwrap(), "mine");
    let units = col.course_units(&c).unwrap();
    assert_eq!(units.len(), s.units.len(), "missing units are skipped");
    assert!(units[0].lessons[0].passed());

    // Deleting the course takes its starter units; installing again starts fresh.
    col.delete_course(&c.id, T0 + 5).unwrap();
    assert!(col.courses().unwrap().is_empty());
    assert!(col.unit(&units[0].id).is_err());
    let again = col.install_starter(s, T0 + 6).unwrap();
    assert_ne!(again.id, c.id);
    assert!(!col.course_units(&again).unwrap()[0].lessons[0].passed());
}

#[test]
fn xp_and_lessons_keep_the_streak_with_one_repair_a_week() {
    let (_d, col) = open();
    let w = window(T0 + 10 * DAY);
    let p = col.progress(w).unwrap();
    assert_eq!(
        (p.xp_today, p.xp_total, p.streak, p.can_repair),
        (0, 0, 0, false)
    );

    // Studied two and three days ago, missed yesterday.
    col.log_xp(10, "lesson", w.day_start - 3 * DAY + HOUR)
        .unwrap();
    col.log_xp(15, "lesson", w.day_start - 2 * DAY + HOUR)
        .unwrap();
    let p = col.progress(w).unwrap();
    assert_eq!((p.xp_total, p.streak, p.can_repair), (25, 0, true));
    assert!(col.repair_streak(w).unwrap());
    let p = col.progress(w).unwrap();
    assert_eq!((p.streak, p.can_repair), (3, false));

    col.log_xp(10, "lesson", w.now).unwrap();
    let p = col.progress(w).unwrap();
    assert_eq!((p.xp_today, p.streak), (10, 4));
    assert_eq!(
        col.stats(None, w).unwrap().streak,
        4,
        "Stats counts lessons too"
    );

    // Another gap within the week can't be repaired.
    let later = window(T0 + 13 * DAY);
    col.log_xp(10, "lesson", later.day_start - 2 * DAY + HOUR)
        .unwrap();
    assert!(!col.repair_streak(later).unwrap());
}
