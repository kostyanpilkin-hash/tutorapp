//! Интеграционные тесты сходимости двух баз по спецификации T2.2.
//! Схема настоящая (полные миграции), триггеры и надгробия боевые.
//! Хост заменён прямой передачей с честным таймингом: обе очереди собираются
//! ДО применения — ровно как в бою, где оба устройства push-ят до pull-а.
#![cfg(test)]

use rusqlite::Connection;
use tutor_sync::{apply_batch, collect_outbox, mark_pushed};

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    crate::db::migrations::run(&conn).unwrap();
    conn
}

fn dbs() -> (Connection, Connection) {
    (db(), db())
}

fn device(conn: &Connection) -> String {
    conn.query_row("SELECT value FROM _sync_meta WHERE key = 'device_id'", [], |r| r.get(0))
        .unwrap()
}

/// Один раунд обмена с честным таймингом: обе очереди собраны до применения.
fn exchange(a: &Connection, b: &Connection) {
    let da = device(a);
    let db_ = device(b);
    let ca = collect_outbox(a, &da, 10000).unwrap();
    let cb = collect_outbox(b, &db_, 10000).unwrap();
    let wa = ca.iter().map(|c| c.client_seq).max();
    let wb = cb.iter().map(|c| c.client_seq).max();
    apply_batch(b, &db_, &ca).unwrap();
    apply_batch(a, &da, &cb).unwrap();
    if let Some(s) = wa {
        mark_pushed(a, s).unwrap();
    }
    if let Some(s) = wb {
        mark_pushed(b, s).unwrap();
    }
}

// ---------- фикстуры ----------

fn insert_student(conn: &Connection, id: &str, name: &str) {
    conn.execute(
        "INSERT INTO students (id, name, created_at, updated_at) VALUES (?1, ?2, '1', '1')",
        rusqlite::params![id, name],
    )
    .unwrap();
}

fn rename_student(conn: &Connection, id: &str, name: &str) {
    conn.execute("UPDATE students SET name = ?1 WHERE id = ?2", rusqlite::params![name, id])
        .unwrap();
}

fn insert_lesson(conn: &Connection, id: &str) {
    conn.execute(
        "INSERT INTO lessons (id, student_name, subject, start_at, created_at, updated_at)
         VALUES (?1, 'Иван', 'Math', '2026-12-24T10:00:00Z', '1', '1')",
        [id],
    )
    .unwrap();
}

fn retitle_lesson(conn: &Connection, id: &str, subject: &str) {
    conn.execute("UPDATE lessons SET subject = ?1 WHERE id = ?2", rusqlite::params![subject, id])
        .unwrap();
}

fn student_name(conn: &Connection, id: &str) -> Option<String> {
    conn.query_row("SELECT name FROM students WHERE id = ?1", [id], |r| r.get(0)).ok()
}

fn lesson_subject(conn: &Connection, id: &str) -> Option<String> {
    conn.query_row("SELECT subject FROM lessons WHERE id = ?1", [id], |r| r.get(0)).ok()
}

fn tombstone(conn: &Connection, table: &str, row_id: &str) -> Option<i64> {
    conn.query_row(
        "SELECT version FROM _tombstones WHERE table_name = ?1 AND row_id = ?2",
        rusqlite::params![table, row_id],
        |r| r.get(0),
    )
    .ok()
}

fn overwrite_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM _overwrites", [], |r| r.get(0)).unwrap()
}

fn overwrite_pairs(conn: &Connection) -> Vec<(String, String)> {
    let mut st = conn.prepare("SELECT loser_json, winner_json FROM _overwrites").unwrap();
    st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

fn outbox_len(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM _outbox", [], |r| r.get(0)).unwrap()
}

// ---------- тесты спецификации ----------

#[test]
fn independent_edits_converge() {
    let (a, b) = dbs();
    insert_student(&a, "s1", "Иван");
    insert_lesson(&a, "l1");
    exchange(&a, &b);
    // Обе стороны правят РАЗНЫЕ строки.
    rename_student(&a, "s1", "Пётр");
    retitle_lesson(&b, "l1", "Physics");
    exchange(&a, &b);
    assert_eq!(student_name(&a, "s1").as_deref(), Some("Пётр"));
    assert_eq!(student_name(&b, "s1").as_deref(), Some("Пётр"));
    assert_eq!(lesson_subject(&a, "l1").as_deref(), Some("Physics"));
    assert_eq!(lesson_subject(&b, "l1").as_deref(), Some("Physics"));
    assert_eq!(overwrite_count(&a), 0, "независимые правки — без перезаписей");
    assert_eq!(overwrite_count(&b), 0);
}

#[test]
fn diverging_edits_lww_with_overwrite() {
    let (a, b) = dbs();
    insert_student(&a, "s1", "Иван");
    exchange(&a, &b);
    // A правит дважды (v3), B — один раз (v2): побеждает A по версии.
    rename_student(&a, "s1", "Победитель");
    rename_student(&a, "s1", "Победитель финальный");
    rename_student(&b, "s1", "Проигравший");
    exchange(&a, &b);
    assert_eq!(student_name(&a, "s1").as_deref(), Some("Победитель финальный"));
    assert_eq!(student_name(&b, "s1").as_deref(), Some("Победитель финальный"), "сошлись");
    // На B проигравшая локальная правка — в перезаписях с обоими снимками.
    let ow_b = overwrite_pairs(&b);
    assert_eq!(ow_b.len(), 1);
    assert!(ow_b[0].0.contains("Проигравший"), "loser — правка B");
    assert!(ow_b[0].1.contains("Победитель финальный"), "winner — правка A");
    // И на A отклонённая чужая правка тоже видна.
    let ow_a = overwrite_pairs(&a);
    assert_eq!(ow_a.len(), 1);
    assert!(ow_a[0].0.contains("Проигравший"));
}

#[test]
fn delete_reaches_other_side() {
    let (a, b) = dbs();
    insert_student(&a, "s1", "Иван");
    insert_lesson(&a, "l1");
    exchange(&a, &b);
    assert!(lesson_subject(&b, "l1").is_some());
    a.execute("DELETE FROM lessons WHERE id = 'l1'", []).unwrap();
    exchange(&a, &b);
    assert!(lesson_subject(&a, "l1").is_none());
    assert!(lesson_subject(&b, "l1").is_none(), "удаление доехало");
    assert!(tombstone(&b, "lessons", "l1").is_some(), "надгробие есть и на B");
}

#[test]
fn zombie_stays_dead() {
    let (a, b) = dbs();
    insert_student(&a, "s1", "Иван");
    insert_lesson(&a, "l1");
    exchange(&a, &b);
    // A удаляет занятие после правок (надгробие v5: v1 + 3 правки + удаление).
    for s in ["x", "y", "z"] {
        retitle_lesson(&a, "l1", s);
    }
    a.execute("DELETE FROM lessons WHERE id = 'l1'", []).unwrap();
    // B тем временем офлайн правит то же занятие.
    retitle_lesson(&b, "l1", "запоздалая правка");
    exchange(&a, &b);
    assert!(lesson_subject(&a, "l1").is_none(), "на A не воскресло");
    assert!(lesson_subject(&b, "l1").is_none(), "на B не воскресло");
    assert!(overwrite_count(&a) >= 1, "запоздалая правка отклонена и видна на A");
    assert!(overwrite_count(&b) >= 1, "проигрыш правки B виден на B");
    // И после всего обмен закончен: очереди пусты, эха нет.
    exchange(&a, &b);
    assert!(lesson_subject(&a, "l1").is_none());
    assert!(lesson_subject(&b, "l1").is_none());
}

#[test]
fn parallel_same_count_edits_converge() {
    // Оба правят v1→v2 независимо — ничья по версии, победитель детерминирован.
    let winner_for_order = |first_ab: bool| {
        let (a, b) = dbs();
        insert_student(&a, "s1", "Иван");
        exchange(&a, &b);
        rename_student(&a, "s1", "Вариант А");
        rename_student(&b, "s1", "Вариант Б");
        if first_ab {
            exchange(&a, &b);
        } else {
            exchange(&b, &a);
        }
        (student_name(&a, "s1"), student_name(&b, "s1"))
    };
    let (a1, b1) = winner_for_order(true);
    let (a2, b2) = winner_for_order(false);
    assert_eq!(a1, b1, "сошлись при порядке A→B");
    assert_eq!(a2, b2, "сошлись при порядке B→A");
    assert_eq!(a1, a2, "победитель не зависит от порядка обмена");
}

#[test]
fn archive_restore_loses_to_tombstone() {
    let (a, b) = dbs();
    insert_student(&a, "s1", "Иван");
    insert_lesson(&a, "l1");
    exchange(&a, &b);
    // A правит и удаляет занятие: надгробие v5 (v1 + 3 правки + удаление).
    // Удаление синхронизируется — строки нет ни на одном устройстве.
    for s in ["x", "y", "z"] {
        retitle_lesson(&a, "l1", s);
    }
    a.execute("DELETE FROM lessons WHERE id = 'l1'", []).unwrap();
    exchange(&a, &b);
    assert!(lesson_subject(&b, "l1").is_none());
    assert!(tombstone(&b, "lessons", "l1").is_some());
    // Теперь B «восстанавливает» занятие из архива: строка рождается заново
    // с v1 — ровно так работает восстановление после правок T2.1. Перерождение
    // законно: строки на B нет. Но линия удаления новее — v5 против v1.
    insert_lesson(&b, "l1");
    exchange(&a, &b);
    // На A восстановление отклонено надгробием и видно в перезаписях —
    // репетитор увидит и решит сам: позднее действие человека здесь
    // хронологически новее, но версионно старее, и автоматика не берёт на себя
    // выбор за него. Возврат проигравшей в T2.3 — новая правка с новой версией,
    // которая сойдётся уже штатно.
    assert!(lesson_subject(&a, "l1").is_none(), "на A не воскресло");
    let ow = overwrite_pairs(&a);
    assert!(ow.iter().any(|(loser, _)| loser.contains("l1")), "проигравшее восстановление в журнале");
    let v: i64 = a
        .query_row("SELECT version FROM _tombstones WHERE table_name = 'lessons' AND row_id = 'l1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, 5, "надгробие нетронуто");
}

#[test]
fn idempotent_repush() {
    let (a, b) = dbs();
    insert_student(&a, "s1", "Иван");
    rename_student(&a, "s1", "Пётр");
    // Одна и та же пачка применяется дважды (повторная посылка после падения).
    let da = device(&a);
    let batch = collect_outbox(&a, &da, 10000).unwrap();
    let db_ = device(&b);
    let queue_before = outbox_len(&b);
    apply_batch(&b, &db_, &batch).unwrap();
    let before = overwrite_count(&b);
    apply_batch(&b, &db_, &batch).unwrap();
    assert_eq!(overwrite_count(&b), before, "повтор не плодит перезаписи");
    assert_eq!(student_name(&b, "s1").as_deref(), Some("Пётр"));
    assert_eq!(outbox_len(&b), queue_before, "очередь B не растёт от применения — эха нет");
}

#[test]
fn soft_delete_and_restore() {
    let (a, b) = dbs();
    insert_student(&a, "s1", "Иван");
    a.execute(
        "INSERT INTO homework (id, student_id, text, assigned_at, created_at, updated_at)
         VALUES ('h1', 's1', 'параграф 5', '1', '1', '1')",
        [],
    )
    .unwrap();
    exchange(&a, &b);
    let hw_exists = |c: &Connection| -> bool {
        c.query_row("SELECT 1 FROM homework WHERE id = 'h1'", [], |_| Ok(())).is_ok()
    };
    let hw_deleted = |c: &Connection| -> bool {
        c.query_row("SELECT deleted_at IS NOT NULL FROM homework WHERE id = 'h1'", [], |r| r.get::<_, bool>(0))
            .unwrap_or(false)
    };
    assert!(hw_exists(&b));
    // Мягкое удаление доезжает как upsert с deleted_at.
    a.execute("UPDATE homework SET deleted_at = '2', updated_at = '2' WHERE id = 'h1'", []).unwrap();
    exchange(&a, &b);
    assert!(hw_deleted(&a));
    assert!(hw_deleted(&b), "томбстоун мягкого удаления доехал");
    // Отмена удаления доезжает обратно.
    a.execute("UPDATE homework SET deleted_at = NULL, updated_at = '3' WHERE id = 'h1'", []).unwrap();
    exchange(&a, &b);
    assert!(!hw_deleted(&b), "восстановление доехало");
    assert_eq!(overwrite_count(&a) + overwrite_count(&b), 0, "без перезаписей");
}

#[test]
fn composite_key_rows_converge() {
    let (a, b) = dbs();
    insert_student(&a, "s1", "Иван");
    insert_lesson(&a, "l1");
    a.execute("INSERT INTO lesson_students (lesson_id, student_id, cost) VALUES ('l1', 's1', 30)", []).unwrap();
    a.execute(
        "INSERT INTO reminder_snoozes (lesson_id, instance_start, minutes_before, snooze_until)
         VALUES ('l1', '2026-12-24T10:00:00Z', 15, '2999-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    exchange(&a, &b);
    let link_cost = |c: &Connection| -> Option<f64> {
        c.query_row("SELECT cost FROM lesson_students WHERE lesson_id = 'l1' AND student_id = 's1'", [], |r| r.get(0))
            .ok()
    };
    assert_eq!(link_cost(&b), Some(30.0), "связка доехала");
    // Правка составного ключа доезжает.
    a.execute("UPDATE lesson_students SET cost = 42 WHERE lesson_id = 'l1' AND student_id = 's1'", []).unwrap();
    exchange(&a, &b);
    assert_eq!(link_cost(&b), Some(42.0));
    // Удаление снуza доезжает.
    a.execute("DELETE FROM reminder_snoozes WHERE lesson_id = 'l1'", []).unwrap();
    exchange(&a, &b);
    let n: i64 = b.query_row("SELECT COUNT(*) FROM reminder_snoozes", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0, "удаление строки с составным ключом доехало");
    assert!(tombstone(&b, "reminder_snoozes", "l1\u{1f}2026-12-24T10:00:00Z\u{1f}15").is_some());
}

// ---------- сквозные сценарии T2.3: клиентский цикл через настоящий хост ----------

use std::sync::Mutex;
use tutor_sync::{create_host_schema, host_router};

fn mutex_db() -> Mutex<Connection> {
    Mutex::new(db())
}

/// Настоящий хост на свободном порту в этом же процессе.
async fn spawn_host() -> String {
    let hconn = Connection::open_in_memory().unwrap();
    create_host_schema(&hconn).unwrap();
    let app = host_router(std::sync::Arc::new(Mutex::new(hconn)));
    let listener = tokio::net::TcpListener::bind(std::net::SocketAddr::from(([127, 0, 0, 1], 0))).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://127.0.0.1:{port}")
}

fn overwrite_count_m(m: &Mutex<Connection>) -> i64 {
    overwrite_count(&m.lock().unwrap())
}

#[tokio::test]
async fn full_loop_converges_two_real_dbs() {
    let host = spawn_host().await;
    let a = mutex_db();
    let b = mutex_db();
    {
        let conn = a.lock().unwrap();
        insert_student(&conn, "s1", "Иван");
        insert_lesson(&conn, "l1");
    }
    let ra = tutor_sync::sync_once(&a, &host).await.unwrap();
    assert!(ra.pushed >= 2, "ученик и занятие уехали: {}", ra.pushed);
    let rb = tutor_sync::sync_once(&b, &host).await.unwrap();
    assert!(rb.pulled >= 2);
    {
        let conn = b.lock().unwrap();
        assert_eq!(student_name(&conn, "s1").as_deref(), Some("Иван"));
        assert!(lesson_subject(&conn, "l1").is_some(), "занятие доехало через живой хост");
        // last_seq продвинулся — повторный прогон пустой.
    }
    let rb2 = tutor_sync::sync_once(&b, &host).await.unwrap();
    assert_eq!(rb2.pulled, 0, "повтор пуст — водораздел на месте");
    assert_eq!(overwrite_count_m(&a), 0);
    assert_eq!(overwrite_count_m(&b), 0);
}

#[tokio::test]
async fn independent_histories_same_content_no_overwrite_storm() {
    // Review Focus 2: две базы, в каждой НЕЗАВИСИМО создан одинаковый ученик
    // с одинаковым id и содержимым — первый обмен не должен устроить лавину
    // перезаписей: идемпотентный пропуск по same_content гасит шторм.
    let host = spawn_host().await;
    let a = mutex_db();
    let b = mutex_db();
    {
        insert_student(&a.lock().unwrap(), "s1", "Иван");
        insert_student(&b.lock().unwrap(), "s1", "Иван");
    }
    tutor_sync::sync_once(&a, &host).await.unwrap();
    tutor_sync::sync_once(&b, &host).await.unwrap();
    tutor_sync::sync_once(&a, &host).await.unwrap();
    assert_eq!(overwrite_count_m(&a), 0, "одинаковое содержимое — не конфликт");
    assert_eq!(overwrite_count_m(&b), 0);
    let conn = b.lock().unwrap();
    assert_eq!(student_name(&conn, "s1").as_deref(), Some("Иван"));
}

#[tokio::test]
async fn edit_during_flight_then_next_edit_converges() {
    // Review Focus 5: A правит и пушит; B до pull-а правит ту же строку —
    // встреча честно журналируется; следующая правка B уезжает на A.
    let host = spawn_host().await;
    let a = mutex_db();
    let b = mutex_db();
    {
        insert_student(&a.lock().unwrap(), "s1", "Иван");
    }
    tutor_sync::sync_once(&a, &host).await.unwrap();
    tutor_sync::sync_once(&b, &host).await.unwrap();
    // A правит дважды (v3) и уезжает на хост; B офлайн правит один раз (v2).
    {
        let conn = a.lock().unwrap();
        rename_student(&conn, "s1", "Пётр");
        rename_student(&conn, "s1", "Пётр второй");
    }
    tutor_sync::sync_once(&a, &host).await.unwrap();
    {
        rename_student(&b.lock().unwrap(), "s1", "Локальная правка B");
    }
    tutor_sync::sync_once(&b, &host).await.unwrap();
    {
        let conn = b.lock().unwrap();
        assert_eq!(student_name(&conn, "s1").as_deref(), Some("Пётр второй"), "новейшая версия победила");
        assert_eq!(overwrite_count(&conn), 1, "встреча видна на B");
    }
    // Следующая правка на B — новая версия поверх победителя, доезжает до A.
    {
        rename_student(&b.lock().unwrap(), "s1", "Финал от B");
    }
    tutor_sync::sync_once(&b, &host).await.unwrap();
    tutor_sync::sync_once(&a, &host).await.unwrap();
    {
        let conn = a.lock().unwrap();
        assert_eq!(student_name(&conn, "s1").as_deref(), Some("Финал от B"), "правка поверх победителя доехала");
    }
}

#[tokio::test]
async fn first_sync_of_history_db_is_clean() {
    // База с посевом очереди подключается к пустому хосту: весь посев уезжает,
    // ничего не приезжает, перезаписей нет.
    let host = spawn_host().await;
    let a = mutex_db();
    {
        let conn = a.lock().unwrap();
        insert_student(&conn, "s1", "Иван");
        insert_lesson(&conn, "l1");
    }
    let r = tutor_sync::sync_once(&a, &host).await.unwrap();
    assert!(r.pushed >= 2, "посев уехал");
    assert_eq!(r.pulled, 0, "пустая лента — ничего не приезжает");
    assert_eq!(overwrite_count_m(&a), 0);
    let conn = a.lock().unwrap();
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM _outbox", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0, "очередь убрана после подтверждения");
}

#[tokio::test]
async fn host_wipe_triggers_reconcile_and_converges() {
    // Старая семья: s1 синхронизирован на оба устройства.
    let host1 = spawn_host().await;
    let a = mutex_db();
    let b = mutex_db();
    {
        let conn = a.lock().unwrap();
        insert_student(&conn, "s1", "Иван");
    }
    tutor_sync::sync_once(&a, &host1).await.unwrap();
    tutor_sync::sync_once(&b, &host1).await.unwrap();
    // Хост умирает. A создаёт s2 — запись в очереди, уехать не успевает.
    {
        insert_student(&a.lock().unwrap(), "s2", "Пётр");
    }
    // Хост пересоздан: новая пустая лента, новая эпоха.
    let host2 = spawn_host().await;
    assert_ne!(host1, host2);
    for _ in 0..3 {
        tutor_sync::sync_once(&a, &host2).await.unwrap();
        tutor_sync::sync_once(&b, &host2).await.unwrap();
    }
    for (label, m) in [("A", &a), ("B", &b)] {
        let conn = m.lock().unwrap();
        assert_eq!(student_name(&conn, "s1").as_deref(), Some("Иван"), "s1 пережил смену семьи на {label}");
        assert_eq!(student_name(&conn, "s2").as_deref(), Some("Пётр"), "s2 доехал на {label}");
    }
    // Эпоха новой семьи записана на обоих.
    let conn = a.lock().unwrap();
    let epoch_a = tutor_sync::client::meta_get(&conn, "sync_epoch").unwrap_or_default();
    assert!(!epoch_a.is_empty());
}

#[tokio::test]
async fn reconcile_sweep_resends_rows_missing_from_stream() {
    // Локальная строка, вообще не представленная в новой ленте,
    // досылается сверкой — и доезжает до другого устройства.
    let host1 = spawn_host().await;
    let a = mutex_db();
    let b = mutex_db();
    {
        let conn = a.lock().unwrap();
        insert_student(&conn, "s1", "Иван");
    }
    tutor_sync::sync_once(&a, &host1).await.unwrap();
    tutor_sync::sync_once(&b, &host1).await.unwrap();
    // B создаёт своего ученика до конца не синхронизируясь, хост умирает.
    {
        insert_student(&b.lock().unwrap(), "s-b", "Мария");
    }
    let host2 = spawn_host().await;
    // Первый раунд: оба перечитывают с нуля; второй — досланное сверкой едет.
    for _ in 0..3 {
        tutor_sync::sync_once(&b, &host2).await.unwrap();
        tutor_sync::sync_once(&a, &host2).await.unwrap();
    }
    let conn = a.lock().unwrap();
    assert_eq!(student_name(&conn, "s-b").as_deref(), Some("Мария"), "строка B дослана сверкой и доехала до A");
}

#[tokio::test]
async fn reconcile_does_not_resurrect_tombstoned() {
    // Удаление НЕ успевает уехать до гибели хоста: в новой семье запись об
    // удалении приезжает из очереди A, а сверка на B переотправляет живую
    // строку — встреча разрешается по версиям: удаление новее, строка не
    // воскресает ни на одном устройстве.
    let host1 = spawn_host().await;
    let a = mutex_db();
    let b = mutex_db();
    {
        let conn = a.lock().unwrap();
        insert_lesson(&conn, "l1");
    }
    tutor_sync::sync_once(&a, &host1).await.unwrap();
    tutor_sync::sync_once(&b, &host1).await.unwrap();
    // A правит и удаляет — записи копятся в очереди, хост уже умер.
    {
        let conn = a.lock().unwrap();
        for s in ["x", "y", "z"] {
            retitle_lesson(&conn, "l1", s);
        }
        conn.execute("DELETE FROM lessons WHERE id = 'l1'", []).unwrap();
    }
    let host2 = spawn_host().await;
    for _ in 0..4 {
        tutor_sync::sync_once(&a, &host2).await.unwrap();
        tutor_sync::sync_once(&b, &host2).await.unwrap();
    }
    for (label, m) in [("A", &a), ("B", &b)] {
        let conn = m.lock().unwrap();
        assert!(lesson_subject(&conn, "l1").is_none(), "зомби не воскрес на {label}");
    }
}

// ---------- возврат проигравшей (T2.3 задача 4) ----------

fn journal_overwrite_manually(conn: &Connection, table: &str, row_id: &str, loser: &str, winner: &str) -> String {
    let id = format!("ow-{}", row_id);
    conn.execute(
        "INSERT INTO _overwrites (id, table_name, row_id, loser_json, winner_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, '1')",
        rusqlite::params![id, table, row_id, loser, winner],
    )
    .unwrap();
    id
}

fn outbox_versions(conn: &Connection, table: &str, row_id: &str) -> Vec<i64> {
    let mut st = conn
        .prepare("SELECT version FROM _outbox WHERE table_name = ?1 AND row_id = ?2 ORDER BY seq")
        .unwrap();
    st.query_map(rusqlite::params![table, row_id], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

#[test]
fn restore_upsert_loser_over_upsert_winner() {
    let conn = db();
    insert_student(&conn, "s1", "зародыш");
    rename_student(&conn, "s1", "промежуток");
    rename_student(&conn, "s1", "Победитель");
    // Локальная строка на версии победителя v3 — как и бывает в жизни:
    // перезапись родилась применением победителя.
    let loser = r#"{"id":"s1","name":"Проигравший","version":2,"created_at":"1","updated_at":"1","archived":0}"#;
    let winner = r#"{"id":"s1","name":"Победитель","version":3,"created_at":"1","updated_at":"1","archived":0}"#;
    let ow = journal_overwrite_manually(&conn, "students", "s1", loser, winner);
    tutor_sync::restore_loser(&conn, &ow).unwrap();
    assert_eq!(student_name(&conn, "s1").as_deref(), Some("Проигравший"), "содержимое возвращено");
    let v: i64 = conn.query_row("SELECT version FROM students WHERE id = 's1'", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 4, "возврат — winner+1, он новее всего в линии");
    assert!(!outbox_versions(&conn, "students", "s1").is_empty(), "возврат журналируется");
    let seen: i64 = conn.query_row("SELECT seen FROM _overwrites WHERE id = ?1", [ow], |r| r.get(0)).unwrap();
    assert_eq!(seen, 1, "перезапись отмечена просмотренной");
}

#[test]
fn restore_upsert_loser_over_delete_winner() {
    let conn = db();
    insert_lesson(&conn, "l1");
    for s in ["x", "y", "z"] {
        retitle_lesson(&conn, "l1", s);
    }
    conn.execute("DELETE FROM lessons WHERE id = 'l1'", []).unwrap();
    let tomb = tombstone(&conn, "lessons", "l1").unwrap();
    assert_eq!(tomb, 5);
    // Проигравшее содержимое строки против победившего удаления.
    let loser = r#"{"id":"l1","student_name":"Иван","subject":"Math","start_at":"2026-12-24T10:00:00Z","created_at":"1","updated_at":"1"}"#;
    let winner = r#"{"op":"delete","version":5}"#;
    let ow = journal_overwrite_manually(&conn, "lessons", "l1", loser, winner);
    tutor_sync::restore_loser(&conn, &ow).unwrap();
    assert!(lesson_subject(&conn, "l1").is_some(), "строка вернулась");
    let v: i64 = conn.query_row("SELECT version FROM lessons WHERE id = 'l1'", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 6, "перерождение новее надгробия: v{} > v5", v);
    assert!(tombstone(&conn, "lessons", "l1").is_none(), "надгробие снято перерождением");
    // И журнал увозит именно шестую версию, а не единицу — иначе на других
    // устройствах возврат проиграл бы тому же надгробию.
    let vers = outbox_versions(&conn, "lessons", "l1");
    assert!(vers.contains(&6), "журнал увозит v6, есть {vers:?}");
}

#[test]
fn restore_delete_loser() {
    // Review Focus 3: проигравшее — метка удаления, а не строка. Возврат
    // обязан честно удалить, а не упасть.
    let conn = db();
    insert_student(&conn, "s1", "зародыш");
    rename_student(&conn, "s1", "промежуток");
    rename_student(&conn, "s1", "Иван");
    let loser = r#"{"op":"delete","version":2}"#;
    let winner = r#"{"id":"s1","name":"Иван","version":3,"created_at":"1","updated_at":"1","archived":0}"#;
    let ow = journal_overwrite_manually(&conn, "students", "s1", loser, winner);
    tutor_sync::restore_loser(&conn, &ow).unwrap();
    // students защищены архивом от физического удаления в бою, но возврат —
    // честная механика журнала: delete в обход доменных запретов, как и пишут
    // триггеры. Здесь важно: не упали, надгробие новее победителя.
    let tomb = tombstone(&conn, "students", "s1").expect("удаление оставило след");
    assert_eq!(tomb, 4, "надгробие — winner+1");
    assert!(student_name(&conn, "s1").is_none());
}

#[tokio::test]
async fn restored_row_converges() {
    // Возвращённая строка — обычная новая правка: доезжает до другой базы.
    let host = spawn_host().await;
    let a = mutex_db();
    let b = mutex_db();
    {
        let conn = a.lock().unwrap();
        insert_lesson(&conn, "l1");
    }
    tutor_sync::sync_once(&a, &host).await.unwrap();
    tutor_sync::sync_once(&b, &host).await.unwrap();
    // A удаляет, удаление синхронизируется; затем на A возвращаем проигравшее
    // восстановление против надгробия.
    {
        let conn = a.lock().unwrap();
        conn.execute("DELETE FROM lessons WHERE id = 'l1'", []).unwrap();
    }
    tutor_sync::sync_once(&a, &host).await.unwrap();
    tutor_sync::sync_once(&b, &host).await.unwrap();
    {
        let conn = a.lock().unwrap();
        let loser = r#"{"id":"l1","student_name":"Иван","subject":"Math","start_at":"2026-12-24T10:00:00Z","created_at":"1","updated_at":"1"}"#;
        let winner = r#"{"op":"delete","version":2}"#;
        let ow = journal_overwrite_manually(&conn, "lessons", "l1", loser, winner);
        tutor_sync::restore_loser(&conn, &ow).unwrap();
    }
    tutor_sync::sync_once(&a, &host).await.unwrap();
    tutor_sync::sync_once(&b, &host).await.unwrap();
    {
        let conn = b.lock().unwrap();
        assert!(lesson_subject(&conn, "l1").is_some(), "возврат доехал и победил надгробие на B");
    }
}
