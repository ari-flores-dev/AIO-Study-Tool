use std::io::Write;

use super::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
const CRT: i64 = 1_700_000_000;

fn zip_of(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            z.start_file(*name, opts).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }
    buf.into_inner()
}

fn db_bytes(conn: &Connection) -> Vec<u8> {
    conn.serialize(rusqlite::MAIN_DB).unwrap().to_vec()
}

const COMMON: &str = "
    CREATE TABLE notes (id INTEGER PRIMARY KEY, guid TEXT, mid INTEGER, mod INTEGER, usn INTEGER,
        tags TEXT, flds TEXT, sfld TEXT, csum INTEGER, flags INTEGER, data TEXT);
    CREATE TABLE cards (id INTEGER PRIMARY KEY, nid INTEGER, did INTEGER, ord INTEGER, mod INTEGER,
        usn INTEGER, type INTEGER, queue INTEGER, due INTEGER, ivl INTEGER, factor INTEGER,
        reps INTEGER, lapses INTEGER, left INTEGER, odue INTEGER, odid INTEGER, flags INTEGER, data TEXT);
    CREATE TABLE revlog (id INTEGER PRIMARY KEY, cid INTEGER, usn INTEGER, ease INTEGER, ivl INTEGER,
        lastIvl INTEGER, factor INTEGER, time INTEGER, type INTEGER);
    INSERT INTO notes VALUES (10, 'guid-a', 1, 0, 0, ' anatomy heart ',
        'Heart<br>chambers' || char(31) || '<img src=\"heart.png\"> four', '', 0, 0, '');
    INSERT INTO notes VALUES (11, 'guid-b', 2, 0, 0, '',
        '{{c1::ATP}} powers {{c2::cells}}' || char(31) || 'extra', '', 0, 0, '');
    -- A reviewed basic card, a new reverse card, and two cloze cards.
    INSERT INTO cards VALUES (100, 10, 5, 0, 0, 0, 2, 2, 30, 12, 2500, 3, 0, 0, 0, 0, 0, '{\"s\":12.5,\"d\":4.2}');
    INSERT INTO cards VALUES (101, 10, 5, 1, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, '');
    INSERT INTO cards VALUES (102, 11, 6, 0, 0, 0, 2, 2, 31, 5, 2300, 2, 1, 0, 0, 0, 0, '');
    INSERT INTO cards VALUES (103, 11, 6, 1, 0, 0, 1, 1, 1700100000, 0, 2500, 1, 0, 0, 0, 0, 0, '');
    INSERT INTO revlog VALUES (1700000000000, 100, 0, 3, 1, 0, 2500, 4000, 0);
    INSERT INTO revlog VALUES (1700086400000, 100, 0, 3, 4, 1, 2500, 3000, 1);
    INSERT INTO revlog VALUES (1700400000000, 100, 0, 0, 12, 4, 2500, 0, 4);
    INSERT INTO revlog VALUES (1700000001000, 102, 0, 1, 0, 0, 2500, 9000, 0);
";

fn legacy_db() -> Vec<u8> {
    let conn = Connection::open_in_memory().unwrap();
    let models = serde_json::json!({
        "1": {"id": 1, "name": "Basic (and reversed card)", "type": 0,
              "flds": [{"name": "Front", "ord": 0}, {"name": "Back", "ord": 1}],
              "tmpls": [
                {"name": "Card 1", "ord": 0, "qfmt": "{{Front}}", "afmt": "{{FrontSide}}<hr id=answer>{{Back}}"},
                {"name": "Card 2", "ord": 1, "qfmt": "{{Back}}", "afmt": "{{FrontSide}}<hr id=answer>{{Front}}"}
              ]},
        "2": {"id": 2, "name": "Cloze", "type": 1,
              "flds": [{"name": "Text", "ord": 0}, {"name": "Back Extra", "ord": 1}],
              "tmpls": [{"name": "Cloze", "ord": 0, "qfmt": "{{cloze:Text}}", "afmt": "{{cloze:Text}}<br>{{Back Extra}}"}]}
    });
    let decks = serde_json::json!({
        "1": {"id": 1, "name": "Default"},
        "5": {"id": 5, "name": "Medicine::Cardio"},
        "6": {"id": 6, "name": "Biochem"}
    });
    conn.execute_batch(
        "CREATE TABLE col (id INTEGER PRIMARY KEY, crt INTEGER, mod INTEGER, scm INTEGER, ver INTEGER,
            dty INTEGER, usn INTEGER, ls INTEGER, conf TEXT, models TEXT, decks TEXT, dconf TEXT, tags TEXT);",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO col VALUES (1, ?1, 0, 0, 11, 0, 0, 0, '{}', ?2, ?3, '{}', '{}')",
        rusqlite::params![CRT, models.to_string(), decks.to_string()],
    )
    .unwrap();
    conn.execute_batch(COMMON).unwrap();
    db_bytes(&conn)
}

fn check_package(p: &AnkiPackage) {
    assert_eq!(p.created_secs, CRT);
    assert!(
        p.decks
            .iter()
            .any(|d| d.id == 5 && d.name == "Medicine::Cardio")
    );
    assert_eq!(p.notetypes.len(), 2);
    let basic = p.notetypes.iter().find(|n| n.id == 1).unwrap();
    assert!(!basic.cloze);
    assert_eq!(basic.fields, vec!["Front", "Back"]);
    assert_eq!(
        AnkiPackage::template_fields(basic, &basic.templates[1]),
        (vec!["Back".to_string()], vec!["Front".to_string()])
    );
    let cloze = p.notetypes.iter().find(|n| n.id == 2).unwrap();
    assert!(cloze.cloze);
    assert_eq!(
        AnkiPackage::template_fields(cloze, &cloze.templates[0]),
        (vec!["Text".to_string()], vec!["Back Extra".to_string()])
    );
    assert_eq!(p.notes.len(), 2);
    assert_eq!(p.notes[0].tags, vec!["anatomy", "heart"]);
    assert_eq!(p.notes[0].fields[1], "<img src=\"heart.png\"> four");
    assert_eq!(p.cards.len(), 4);
    assert_eq!(p.cards[0].fsrs, Some((12.5, 4.2)));
    assert_eq!(p.cards[2].fsrs, None);
    // The manual reschedule (ease 0, type 4) is left out.
    assert_eq!(p.reviews.len(), 3);
    assert_eq!(p.media.get("heart.png").map(Vec::as_slice), Some(PNG));
}

#[test]
fn reads_legacy_package() {
    let media = serde_json::json!({"0": "heart.png", "1": "missing.mp3"}).to_string();
    let apkg = zip_of(&[
        ("collection.anki2", legacy_db()),
        ("media", media.into_bytes()),
        ("0", PNG.to_vec()),
    ]);
    let p = read_package(&apkg).unwrap();
    check_package(&p);
    assert_eq!(
        p.media.len(),
        1,
        "a listed file missing from the zip is skipped"
    );
}

fn pb_varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    }
}

fn pb_bytes(field: u64, data: &[u8], out: &mut Vec<u8>) {
    pb_varint(field << 3 | 2, out);
    pb_varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

fn zstd(data: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(data, ruzstd::encoding::CompressionLevel::Fastest)
}

fn modern_db() -> Vec<u8> {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE col (id INTEGER PRIMARY KEY, crt INTEGER, mod INTEGER, scm INTEGER, ver INTEGER,
            dty INTEGER, usn INTEGER, ls INTEGER, conf TEXT, models TEXT, decks TEXT, dconf TEXT, tags TEXT);
         CREATE TABLE notetypes (id INTEGER PRIMARY KEY, name TEXT, mtime_secs INTEGER, usn INTEGER, config BLOB);
         CREATE TABLE fields (ntid INTEGER, ord INTEGER, name TEXT, config BLOB);
         CREATE TABLE templates (ntid INTEGER, ord INTEGER, name TEXT, mtime_secs INTEGER, usn INTEGER, config BLOB);
         CREATE TABLE decks (id INTEGER PRIMARY KEY, name TEXT, mtime_secs INTEGER, usn INTEGER, common BLOB, kind BLOB);",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO col VALUES (1, ?1, 0, 0, 18, 0, 0, 0, '', '', '', '', '')",
        [CRT],
    )
    .unwrap();
    let tmpl = |q: &str, a: &str| {
        let mut c = Vec::new();
        pb_bytes(1, q.as_bytes(), &mut c);
        pb_bytes(2, a.as_bytes(), &mut c);
        c
    };
    let cloze_kind: Vec<u8> = vec![0x08, 0x01];
    let ins_nt = "INSERT INTO notetypes VALUES (?1, ?2, 0, 0, ?3)";
    conn.execute(
        ins_nt,
        rusqlite::params![1, "Basic (and reversed card)", Vec::<u8>::new()],
    )
    .unwrap();
    conn.execute(ins_nt, rusqlite::params![2, "Cloze", cloze_kind])
        .unwrap();
    for (nt, ord, name) in [
        (1, 0, "Front"),
        (1, 1, "Back"),
        (2, 0, "Text"),
        (2, 1, "Back Extra"),
    ] {
        conn.execute(
            "INSERT INTO fields VALUES (?1, ?2, ?3, x'')",
            rusqlite::params![nt, ord, name],
        )
        .unwrap();
    }
    let ins_t = "INSERT INTO templates VALUES (?1, ?2, ?3, 0, 0, ?4)";
    conn.execute(
        ins_t,
        rusqlite::params![1, 0, "Card 1", tmpl("{{Front}}", "{{FrontSide}}{{Back}}")],
    )
    .unwrap();
    conn.execute(
        ins_t,
        rusqlite::params![1, 1, "Card 2", tmpl("{{Back}}", "{{FrontSide}}{{Front}}")],
    )
    .unwrap();
    conn.execute(
        ins_t,
        rusqlite::params![
            2,
            0,
            "Cloze",
            tmpl("{{cloze:Text}}", "{{cloze:Text}} {{Back Extra}}")
        ],
    )
    .unwrap();
    for (id, name) in [(1, "Default"), (5, "Medicine\x1fCardio"), (6, "Biochem")] {
        conn.execute(
            "INSERT INTO decks VALUES (?1, ?2, 0, 0, x'', x'')",
            rusqlite::params![id, name],
        )
        .unwrap();
    }
    conn.execute_batch(COMMON).unwrap();
    db_bytes(&conn)
}

#[test]
fn reads_modern_package() {
    let mut entry = Vec::new();
    pb_bytes(1, b"heart.png", &mut entry);
    pb_varint(2 << 3, &mut entry);
    pb_varint(PNG.len() as u64, &mut entry);
    let mut list = Vec::new();
    pb_bytes(1, &entry, &mut list);
    let apkg = zip_of(&[
        ("collection.anki2", legacy_db()),
        ("collection.anki21b", zstd(&modern_db())),
        ("media", zstd(&list)),
        ("0", zstd(PNG)),
    ]);
    let p = read_package(&apkg).unwrap();
    check_package(&p);
}

#[test]
fn rejects_non_packages() {
    assert!(matches!(
        read_package(b"not a zip"),
        Err(ImportError::BadFile(_))
    ));
    let empty = zip_of(&[("readme.txt", b"hi".to_vec())]);
    assert!(matches!(read_package(&empty), Err(ImportError::BadFile(_))));
}

#[test]
fn template_refs() {
    assert_eq!(
        field_refs("{{#Pic}}{{Pic}}{{/Pic}} {{text:Word}} {{type:Word}} {{FrontSide}} {{ Tags }}"),
        vec!["Pic", "Word"]
    );
}
