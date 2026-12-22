//! DB-level tests of the telegram glue that stayed in the desktop host:
//! stable numeric refs for callback buttons. The message *formats* are
//! golden-tested inside the `tutor-bot` crate itself.

use super::*;

fn mem_db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    crate::db::migrations::run(&conn).unwrap();
    conn
}

#[test]
fn telegram_refs_reused_per_occurrence() {
    let conn = mem_db();
    // Same occurrence id returns the same numeric handle (button stability);
    // a new occurrence gets a new one, and resolve_ref round-trips.
    let r1 = create_ref(&conn, "occ-a");
    let r2 = create_ref(&conn, "occ-a");
    let r3 = create_ref(&conn, "occ-b");
    assert_eq!(r1, r2);
    assert_ne!(r1, r3);
    assert_eq!(resolve_ref(&conn, r1), Some("occ-a".to_string()));
    assert_eq!(resolve_ref(&conn, r3), Some("occ-b".to_string()));
    assert_eq!(resolve_ref(&conn, 9999), None);
}

#[test]
fn callback_payload_roundtrip() {
    let d = parse_callback(r#"{"a":"c","r":42,"k":"d"}"#).unwrap();
    assert_eq!(d.a, "c");
    assert_eq!(d.r, Some(42));
    assert_eq!(d.k.as_deref(), Some("d"));
    assert!(parse_callback("not json").is_none());
}

#[test]
fn wizard_session_roundtrip_and_overwrite() {
    // One session per chat: saving a new wizard over the unfinished one
    // replaces it wholesale — the tutor is never stuck in two wizards.
    let conn = mem_db();
    let first = tutor_bot::homework_wizard::WizardSession {
        lesson_key: "l1".into(),
        student_id: "s1".into(),
        text: None,
    };
    super::handlers::wizard_save(&conn, &first).unwrap();
    let loaded = super::handlers::wizard_load(&conn).unwrap();
    assert_eq!(loaded, first);

    let second = tutor_bot::homework_wizard::WizardSession {
        lesson_key: "l2".into(),
        student_id: "s2".into(),
        text: Some("перевести текст".into()),
    };
    super::handlers::wizard_save(&conn, &second).unwrap();
    let loaded = super::handlers::wizard_load(&conn).unwrap();
    assert_eq!(loaded, second);
    assert_eq!(loaded.lesson_key, "l2");

    super::handlers::wizard_clear(&conn);
    assert!(super::handlers::wizard_load(&conn).is_none());
}
