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
    assert_eq!(col.note_types().unwrap().len(), 2);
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
