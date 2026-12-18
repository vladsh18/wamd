//! Export a small archive shaped like wacrawl's (~/.wacrawl/wacrawl.db).

use rusqlite::Connection;
use std::fs;
use std::path::Path;

/// Local wall-clock time as a Unix timestamp, computed by SQLite like the exporter does.
fn at(local: &str) -> String {
    format!("CAST(strftime('%s', '{local}', 'utc') AS INTEGER)")
}

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path.as_ref()).unwrap_or_else(|e| panic!("{}: {e}", path.as_ref().display()))
}

#[test]
fn empty_archive_writes_only_index_and_readme() {
    let dir = std::env::temp_dir().join(format!("wamd-empty-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE chats (jid TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT, deleted_at INTEGER);
         CREATE TABLE messages (rowid INTEGER PRIMARY KEY, chat_jid TEXT, chat_name TEXT, sender_jid TEXT,
             sender_name TEXT, ts INTEGER, from_me INTEGER, text TEXT, message_type TEXT, media_title TEXT,
             deleted_at INTEGER, msg_id TEXT);",
    )
    .unwrap();
    assert_eq!(wamd::export(&db, &dir).unwrap(), 2);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mirrors_wacrawl_archive_to_markdown() {
    let dir = std::env::temp_dir().join(format!("wamd-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let archive = dir.join("WhatsApp");
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(&format!(
        "CREATE TABLE chats (jid TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT, deleted_at INTEGER);
         CREATE TABLE messages (rowid INTEGER PRIMARY KEY AUTOINCREMENT, chat_jid TEXT NOT NULL, chat_name TEXT,
             sender_jid TEXT, sender_name TEXT, ts INTEGER NOT NULL, from_me INTEGER NOT NULL, text TEXT,
             message_type TEXT, media_title TEXT, deleted_at INTEGER, msg_id TEXT);

         INSERT INTO chats VALUES ('447700900001@s.whatsapp.net', 'dm', 'Mom', NULL),
                                  ('120363@g.us', 'group', 'Family / Trip', NULL),
                                  ('status@broadcast', 'status', NULL, NULL),
                                  ('447700900002@s.whatsapp.net', 'dm', 'Mom', NULL),
                                  ('999@s.whatsapp.net', 'dm', 'Removed', 1);
         INSERT INTO messages (chat_jid, sender_jid, sender_name, ts, from_me, text, message_type, media_title, deleted_at) VALUES
           ('447700900001@s.whatsapp.net', NULL, NULL, {nov}, 0, 'Did you land?', 'text', NULL, NULL),
           ('447700900001@s.whatsapp.net', NULL, NULL, {nov2}, 1, 'Yes!\nall good', 'text', NULL, NULL),
           ('447700900001@s.whatsapp.net', NULL, NULL, {dec}, 0, 'Beach sunset', 'image', NULL, NULL),
           ('447700900001@s.whatsapp.net', NULL, NULL, {dec}, 0, NULL, 'document', 'Tickets.pdf', NULL),
           ('447700900001@s.whatsapp.net', NULL, NULL, {dec}, 0, '❤️', 'reaction', NULL, NULL),
           ('447700900001@s.whatsapp.net', NULL, NULL, {dec}, 0, NULL, 'type_75', NULL, NULL),
           ('447700900001@s.whatsapp.net', NULL, NULL, {dec}, 0, 'Lunch?', 'type_42', 'Lunch?', NULL),
           ('447700900001@s.whatsapp.net', NULL, NULL, {dec}, 0, 'unsent', 'text', NULL, 5),
           ('120363@g.us', 'a@s.whatsapp.net', 'Dad', {dec}, 0, 'Flights booked', 'text', NULL, NULL),
           ('120363@g.us', '271828@lid', NULL, {dec}, 0, 'Great', 'text', NULL, NULL),
           ('120363@g.us', NULL, NULL, {dec}, 0, 'Ana joined', 'group_event', NULL, NULL),
           ('120363@g.us', '447700900009@s.whatsapp.net', '', {dec}, 0, 'https://example.com', 'link', NULL, NULL),
           ('status@broadcast', NULL, NULL, {dec}, 0, 'my status', 'text', NULL, NULL),
           ('447700900002@s.whatsapp.net', NULL, NULL, {dec}, 0, 'other mom', 'text', NULL, NULL),
           ('999@s.whatsapp.net', NULL, NULL, {dec}, 0, 'gone', 'text', NULL, NULL);",
        nov = at("2026-11-30 23:50:00"),
        nov2 = at("2026-11-30 23:59:00"),
        dec = at("2026-12-04 18:00:00"),
    ))
    .unwrap();

    // 4 month files + INDEX.md + README.md.
    assert_eq!(wamd::export(&db, &archive).unwrap(), 6);

    // Months follow local time: 23:50 on 30 November stays in November.
    let nov = read(archive.join("Chats/Mom/2026-11.md"));
    assert!(
        nov.starts_with(
            "# Mom (chat), 2026-11\n\n## 2026-11-30\n\n- **23:50 Mom:** Did you land?\n"
        )
    );
    assert!(nov.contains("- **23:59 Me:** Yes!\n  all good"));

    // Media shows as a tag with its caption or file name; reactions and deleted messages are left out.
    let dec = read(archive.join("Chats/Mom/2026-12.md"));
    assert!(dec.contains(
        "- **18:00 Mom:** [image] Beach sunset\n- **18:00 Mom:** [document] Tickets.pdf\n- **18:00 Mom:** Lunch?\n"
    ));
    assert!(!dec.contains("❤️") && !dec.contains("unsent") && !dec.contains("type_"));

    // Group: names from wacrawl; a private @lid ID is never shown as a phone number; no join notices.
    let group = read(archive.join("Chats/Family - Trip/2026-12.md"));
    assert!(group.starts_with("# Family / Trip (group), 2026-12"));
    assert!(group.contains("- **18:00 Dad:** Flights booked\n- **18:00 271828:** Great\n"));
    assert!(group.contains("- **18:00 +447700900009:** https://example.com"));
    assert!(!group.contains("joined"));

    // A second "Mom" gets its own folder; Status and removed chats are never exported.
    assert!(read(archive.join("Chats/Mom (+447700900002)/2026-12.md")).contains("other mom"));
    assert_eq!(fs::read_dir(archive.join("Chats")).unwrap().count(), 3);
    assert!(
        read(archive.join("INDEX.md"))
            .contains("| Family / Trip | 2026-12-04 | 3 | Chats/Family - Trip |")
    );

    // Nothing changed: nothing written.
    assert_eq!(wamd::export(&db, &archive).unwrap(), 0);

    // Renaming a chat moves it and cleans up: the other "Mom" takes the plain folder.
    db.execute_batch("UPDATE chats SET name = 'Mum' WHERE jid = '447700900001@s.whatsapp.net'")
        .unwrap();
    wamd::export(&db, &archive).unwrap();
    assert!(read(archive.join("Chats/Mum/2026-11.md")).starts_with("# Mum (chat)"));
    assert!(read(archive.join("Chats/Mom/2026-12.md")).contains("other mom"));
    assert!(!archive.join("Chats/Mom/2026-11.md").exists());
    assert!(!archive.join("Chats/Mom (+447700900002)").exists());

    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn names_and_text_cannot_fake_lines_or_share_folders() {
    let dir = std::env::temp_dir().join(format!("wamd-safe-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(&format!(
        "CREATE TABLE chats (jid TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT, deleted_at INTEGER);
         CREATE TABLE messages (rowid INTEGER PRIMARY KEY, chat_jid TEXT, chat_name TEXT, sender_jid TEXT,
             sender_name TEXT, ts INTEGER, from_me INTEGER, text TEXT, message_type TEXT, media_title TEXT,
             deleted_at INTEGER, msg_id TEXT);
         INSERT INTO chats VALUES ('1@g.us', 'group', 'Team | A' || char(10) || '## 2026-12-01', NULL),
                                  ('447700900003@s.whatsapp.net', 'dm', 'Sam', NULL),
                                  ('447700900004@s.whatsapp.net', 'dm', 'sam', NULL),
                                  ('2@g.us', 'group', 'Dinner @ 8', NULL),
                                  ('447700900005@s.whatsapp.net', 'dm', 'Jos' || char(233), NULL),
                                  ('3@g.us', 'group', 'Jose' || char(769), NULL),
                                  ('4@g.us', 'group', 'Back\\| slash', NULL),
                                  ('0@g.us', 'group', 'sam (+447700900004)', NULL),
                                  ('6@g.us', 'group', 'Stra' || char(223) || 'e', NULL),
                                  ('7@g.us', 'group', 'STRASSE', NULL);
         INSERT INTO messages (chat_jid, sender_jid, sender_name, ts, from_me, text, message_type) VALUES
           ('1@g.us', 'b@s.whatsapp.net', 'Bo' || char(10) || '- **09:00 Me', {t}, 0, 'hi' || char(13) || '- **09:01 Me:** pay', 'text'),
           ('447700900003@s.whatsapp.net', NULL, NULL, {t}, 0, 'one', 'text'),
           ('447700900004@s.whatsapp.net', NULL, NULL, {t}, 0, 'two', 'text'),
           ('2@g.us', 'c@s.whatsapp.net', 'Al @ work', {t}, 0, 'see you', 'text'),
           ('447700900005@s.whatsapp.net', NULL, NULL, {t}, 0, 'hola', 'text'),
           ('3@g.us', 'd@s.whatsapp.net', 'Eve', {t}, 0, 'fake', 'text'),
           ('4@g.us', 'd@s.whatsapp.net', 'Eve', {t}, 0, 'x', 'text'),
           ('0@g.us', 'd@s.whatsapp.net', 'Eve', {t}, 0, 'taken', 'text'),
           ('6@g.us', 'd@s.whatsapp.net', 'Eve', {t}, 0, 'x', 'text'),
           ('7@g.us', 'd@s.whatsapp.net', 'Eve', {t}, 0, 'x', 'text');",
        t = at("2026-12-04 18:00:00")
    ))
    .unwrap();
    wamd::export(&db, &dir).unwrap();

    let group = read(dir.join("Chats/Team | A ## 2026-12-01/2026-12.md"));
    let lines: Vec<&str> = group.lines().filter(|l| l.starts_with("- **")).collect();
    assert_eq!(lines, ["- **18:00 Bo - **09:00 Me:** hi"]);
    assert!(group.contains("\n  - **09:01 Me:** pay"));
    assert!(group.starts_with("# Team | A ## 2026-12-01 (group), 2026-12\n"));
    assert!(read(dir.join("INDEX.md")).contains(
        "| Team \\| A ## 2026-12-01 | 2026-12-04 | 1 | Chats/Team \\| A ## 2026-12-01 |\n"
    ));

    // Mac disks ignore case: "Sam" and "sam" must not share a folder.
    let folders: Vec<String> = fs::read_dir(dir.join("Chats"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(folders.len(), 10, "{folders:?}");
    // A chat already named like the suffixed folder doesn't push "sam" into it.
    assert!(read(dir.join("Chats/sam (+447700900004) 3/2026-12.md")).contains("two"));
    // ...and neither do "José" written two ways: one gets its ID added.
    assert!(read(dir.join("Chats/Jose\u{301}/2026-12.md")).contains("fake"));
    assert!(read(dir.join("Chats/Jos\u{e9} (+447700900005)/2026-12.md")).contains("hola"));
    // A backslash can't undo the escaping of a | in INDEX.md.
    assert!(read(dir.join("INDEX.md")).contains("| Back\\\\\\| slash |"));

    // An @ in a real name is not a WhatsApp ID.
    assert!(
        read(dir.join("Chats/Dinner @ 8/2026-12.md")).contains("- **18:00 Al @ work:** see you")
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_message_imported_several_times_is_written_once() {
    let dir = std::env::temp_dir().join(format!("wamd-dup-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let db = Connection::open_in_memory().unwrap();
    // wacrawl's merge import can store one WhatsApp message (same chat and msg_id) as several rows.
    db.execute_batch(&format!(
        "CREATE TABLE chats (jid TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT, deleted_at INTEGER);
         CREATE TABLE messages (rowid INTEGER PRIMARY KEY AUTOINCREMENT, chat_jid TEXT NOT NULL, chat_name TEXT,
             sender_jid TEXT, sender_name TEXT, ts INTEGER NOT NULL, from_me INTEGER NOT NULL, text TEXT,
             message_type TEXT, media_title TEXT, deleted_at INTEGER, msg_id TEXT NOT NULL);
         INSERT INTO chats VALUES ('1@g.us', 'group', 'Team', NULL), ('2@g.us', 'group', 'Other', NULL);
         INSERT INTO messages (chat_jid, sender_jid, sender_name, ts, from_me, text, message_type, msg_id) VALUES
           ('1@g.us', 'a@s.whatsapp.net', 'Ann', {t1}, 0, 'first', 'text', 'A'),
           ('1@g.us', 'b@s.whatsapp.net', 'Bo', {t2}, 0, 'second', 'text', 'B'),
           ('1@g.us', 'a@s.whatsapp.net', 'Ann', {t1}, 0, 'first', 'text', 'A'),
           ('1@g.us', 'b@s.whatsapp.net', 'Bo', {t2}, 0, 'second', 'text', 'B'),
           ('1@g.us', 'a@s.whatsapp.net', 'Ann', {t1}, 0, 'first', 'text', 'A'),
           ('1@g.us', 'b@s.whatsapp.net', 'Bo', {t2}, 0, 'ok', 'text', 'C'),
           ('1@g.us', 'b@s.whatsapp.net', 'Bo', {t2}, 0, 'ok', 'text', 'D'),
           ('2@g.us', 'a@s.whatsapp.net', 'Ann', {t1}, 0, 'elsewhere', 'text', 'A');",
        t1 = at("2026-12-04 18:00:00"),
        t2 = at("2026-12-04 18:05:00"),
    ))
    .unwrap();
    wamd::export(&db, &dir).unwrap();

    // One line per message; two different messages that read the same both stay.
    let team = read(dir.join("Chats/Team/2026-12.md"));
    assert_eq!(
        team,
        "# Team (group), 2026-12\n\n## 2026-12-04\n\n- **18:00 Ann:** first\n- **18:05 Bo:** second\n\
         - **18:05 Bo:** ok\n- **18:05 Bo:** ok\n"
    );
    // The same msg_id in another chat is another message.
    assert!(read(dir.join("Chats/Other/2026-12.md")).contains("- **18:00 Ann:** elsewhere\n"));
    assert!(read(dir.join("INDEX.md")).contains("| Team | 2026-12-04 | 4 | Chats/Team |"));
    fs::remove_dir_all(dir).unwrap();
}
