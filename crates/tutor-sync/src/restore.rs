//! Возврат проигравшей версии из журнала перезаписей.
//! Возврат — обычная локальная правка новее победителя (решение Р5 плана
//! T2.3): она журналируется штатно и сама уезжает на другие устройства.
//! Автоматика не выбирает за человека — выбирает человек, а механика делает
//! его выбор сходящимся.
use crate::rows::{delete_row, pk_columns, row_json, split_row_id};
use rusqlite::Connection;
use serde_json::Value;

fn tombstone_version(conn: &Connection, table: &str, row_id: &str) -> Result<Option<i64>, String> {
    conn.query_row(
        "SELECT version FROM _tombstones WHERE table_name = ?1 AND row_id = ?2",
        rusqlite::params![table, row_id],
        |r| r.get(0),
    )
    .map(Some)
    .or_else(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => Ok(None),
        other => Err(other.to_string()),
    })
}

fn is_delete_marker(v: &Value) -> bool {
    v.get("op").and_then(|o| o.as_str()) == Some("delete")
}

/// Возвращает проигравшую версию перезаписи `overwrite_id` и помечает её
/// просмотренной. Три случая:
/// - loser — строка, winner — строка: UPDATE всех полей loser, кроме ключа
///   и version — триггер поднимает версию до winner+1 (локальная строка
///   всегда на версии победителя: перезапись родилась его применением);
/// - loser — строка, winner — delete: перерождение INSERT-ом с явной
///   version = надгробие + 1, иначе возврат проиграл бы тому же надгробию
///   на всех остальных устройствах;
/// - loser — метка delete: честный DELETE, надгробие станет winner+1.
pub fn restore_loser(conn: &Connection, overwrite_id: &str) -> Result<(), String> {
    let (table, row_id, loser_s, _winner_s) = conn
        .query_row(
            "SELECT table_name, row_id, loser_json, winner_json FROM _overwrites WHERE id = ?1",
            [overwrite_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)),
        )
        .map_err(|_| format!("перезапись {overwrite_id} не найдена"))?;
    let loser: Value = serde_json::from_str(&loser_s).map_err(|e| e.to_string())?;

    if is_delete_marker(&loser) {
        // Проигравшее — удаление: возвращаем его честным удалением.
        // Повторное удаление уже отсутствующей строки — не ошибка.
        delete_row(conn, &table, &row_id).map_err(|e| e.to_string())?;
    } else {
        let local = row_json(conn, &table, &row_id).map_err(|e| e.to_string())?;
        let pk = pk_columns(conn, &table).map_err(|e| e.to_string())?;
        let parts = split_row_id(&row_id);
        let map = loser.as_object().ok_or("проигравшая версия — не объект")?;

        if local.is_some() {
            // UPDATE без ключа и version: версию ведёт только триггер.
            let mut sets = Vec::new();
            let mut vals: Vec<rusqlite::types::Value> = Vec::new();
            for (col, v) in map {
                if pk.contains(col) || col == "version" {
                    continue;
                }
                sets.push(format!("{col} = ?"));
                vals.push(crate::rows::json_to_sql(v));
            }
            if sets.is_empty() {
                return Err("в проигравшей версии нечего возвращать".to_string());
            }
            let cond = pk.iter().map(|c| format!("{c} IS ?")).collect::<Vec<_>>().join(" AND ");
            vals.extend(parts.iter().map(|p| rusqlite::types::Value::Text(p.clone())));
            conn.execute(
                &format!("UPDATE {table} SET {} WHERE {cond}", sets.join(", ")),
                rusqlite::params_from_iter(vals.iter()),
            )
            .map_err(|e| e.to_string())?;
        } else {
            // Перерождение против надгробия: версия обязана быть новее него,
            // иначе на других устройствах возврат проиграет повторно.
            let base = tombstone_version(conn, &table, &row_id)?.unwrap_or(0);
            let mut cols = Vec::new();
            let mut vals: Vec<rusqlite::types::Value> = Vec::new();
            for (col, v) in map {
                if col == "version" {
                    continue;
                }
                cols.push(col.clone());
                vals.push(crate::rows::json_to_sql(v));
            }
            cols.push("version".to_string());
            vals.push(rusqlite::types::Value::Integer(base + 1));
            let placeholders = cols.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
            conn.execute(
                &format!("INSERT INTO {table} ({}) VALUES ({placeholders})", cols.join(", ")),
                rusqlite::params_from_iter(vals.iter()),
            )
            .map_err(|e| e.to_string())?;
        }
    }

    conn.execute("UPDATE _overwrites SET seen = 1 WHERE id = ?1", [overwrite_id])
        .map_err(|e| e.to_string())?;
    Ok(())
}
