//! Чтение и запись строк произвольных синхронизируемых таблиц в виде JSON.
//! Ключи JSON — имена колонок (snake_case, без преобразований): протокол
//! внутренний, соответствие колонкам один в один важнее красоты.
use rusqlite::Connection;
use serde_json::{Map, Value};

/// Колонки первичного ключа таблицы. Источник истины — SYNCED_TABLES:
/// у архивных таблиц объявленного ключа в схеме нет вовсе, а составной
/// порядок значим. Для прочих таблиц (toy-таблицы тестов) — pragma fallback.
pub fn pk_columns(conn: &Connection, table: &str) -> Result<Vec<String>, rusqlite::Error> {
    if let Some(t) = tutor_core::sync_tables::SYNCED_TABLES.iter().find(|t| t.name == table) {
        return Ok(t.pk.iter().map(|s| (*s).to_string()).collect());
    }
    let mut st = conn.prepare("SELECT name, pk FROM pragma_table_info(?1) WHERE pk > 0 ORDER BY pk")?;
    let rows = st.query_map([table], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

/// Ключ строки склеен из pk-значений через char(31) — см. решение Д6.
pub fn split_row_id(row_id: &str) -> Vec<String> {
    row_id.split('\u{1f}').map(|s| s.to_string()).collect()
}

fn sql_to_json(v: rusqlite::types::Value) -> Value {
    use rusqlite::types::Value as V;
    match v {
        V::Null => Value::Null,
        V::Integer(i) => Value::from(i),
        V::Real(f) => Value::from(f),
        V::Text(s) => Value::from(s),
        // Blob-колонок в синхронизируемой схеме нет; на всякий случай — hex.
        V::Blob(b) => Value::from(b.iter().map(|x| format!("{x:02x}")).collect::<String>()),
    }
}

pub fn json_to_sql(v: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as V;
    match v {
        Value::Null => V::Null,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                V::Integer(i)
            } else {
                V::Real(n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => V::Text(s.clone()),
        Value::Bool(b) => V::Integer(*b as i64),
        other => V::Text(other.to_string()),
    }
}

/// Полная строка таблицы как JSON-объект; None — строки нет.
pub fn row_json(conn: &Connection, table: &str, row_id: &str) -> Result<Option<Value>, rusqlite::Error> {
    let pk = pk_columns(conn, table)?;
    let parts = split_row_id(row_id);
    let cond = pk.iter().map(|c| format!("{c} IS ?")).collect::<Vec<_>>().join(" AND ");
    let sql = format!("SELECT * FROM {table} WHERE {cond}");
    let mut st = conn.prepare(&sql)?;
    let names: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = st.query(rusqlite::params_from_iter(parts.iter().map(|p| p as &dyn rusqlite::types::ToSql)))?;
    let row = match rows.next()? {
        Some(r) => r,
        None => return Ok(None),
    };
    let mut map = Map::new();
    for (i, name) in names.iter().enumerate() {
        map.insert(name.clone(), sql_to_json(row.get::<_, rusqlite::types::Value>(i)?));
    }
    Ok(Some(Value::Object(map)))
}

/// Перечень ключей всех живых строк таблицы в формате журнала (pk-значения
/// склеены char(31), NULL — пустая строка — ровно как в триггерах).
pub fn live_row_ids(conn: &Connection, table: &str) -> Result<Vec<String>, rusqlite::Error> {
    let pk = pk_columns(conn, table)?;
    if pk.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!("SELECT {} FROM {table}", pk.join(", "));
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map([], |r| {
        let mut parts = Vec::new();
        for i in 0..pk.len() {
            let v = r.get::<_, rusqlite::types::Value>(i)?;
            parts.push(match v {
                rusqlite::types::Value::Null => String::new(),
                rusqlite::types::Value::Integer(n) => n.to_string(),
                rusqlite::types::Value::Real(f) => f.to_string(),
                rusqlite::types::Value::Text(s) => s,
                rusqlite::types::Value::Blob(b) => b.iter().map(|x| format!("{x:02x}")).collect::<String>(),
            });
        }
        Ok(parts.join("\u{1f}"))
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn table_columns(conn: &Connection, table: &str) -> Result<Vec<String>, rusqlite::Error> {
    let mut st = conn.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let rows = st.query_map([table], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

/// Записывает строку: UPDATE по pk, при промахе — INSERT.
///
/// Сознательно не upsert-конструкция: у архивных таблиц нет объявленных
/// уникальных ограничений, ON CONFLICT не на что опереть. DELETE+INSERT не
/// используется никогда — он бы штамповал ложные надгробия delete-триггером.
/// Обе операции внутри транзакции вызывающего — гонки нет.
pub fn write_row(conn: &Connection, table: &str, row: &Value) -> Result<(), rusqlite::Error> {
    let map = match row.as_object() {
        Some(m) => m,
        None => return Ok(()),
    };
    let cols = table_columns(conn, table)?;
    let pk = pk_columns(conn, table)?;
    let present: Vec<&String> = cols.iter().filter(|c| map.contains_key(*c)).collect();
    let non_pk: Vec<&String> = present.iter().filter(|c| !pk.contains(*c)).copied().collect();

    if !non_pk.is_empty() {
        let set = non_pk.iter().map(|c| format!("{c} = ?")).collect::<Vec<_>>().join(", ");
        let cond = pk.iter().map(|c| format!("{c} IS ?")).collect::<Vec<_>>().join(" AND ");
        let sql = format!("UPDATE {table} SET {set} WHERE {cond}");
        let mut values: Vec<rusqlite::types::Value> = non_pk.iter().map(|c| json_to_sql(&map[c.as_str()])).collect();
        for c in &pk {
            values.push(json_to_sql(map.get(c).unwrap_or(&Value::Null)));
        }
        if conn.execute(&sql, rusqlite::params_from_iter(values))? > 0 {
            return Ok(());
        }
    } else {
        // Строка из одних ключевых колонок: проверить существование.
        let cond = pk.iter().map(|c| format!("{c} IS ?")).collect::<Vec<_>>().join(" AND ");
        let sql = format!("SELECT 1 FROM {table} WHERE {cond}");
        let values: Vec<rusqlite::types::Value> = pk.iter().map(|c| json_to_sql(map.get(c).unwrap_or(&Value::Null))).collect();
        if conn.prepare(&sql)?.query(rusqlite::params_from_iter(values))?.next()?.is_some() {
            return Ok(());
        }
    }

    let names = present.iter().map(|c| c.as_str()).collect::<Vec<_>>().join(", ");
    let placeholders = vec!["?"; present.len()].join(",");
    let sql = format!("INSERT INTO {table} ({names}) VALUES ({placeholders})");
    let values: Vec<rusqlite::types::Value> = present.iter().map(|c| json_to_sql(&map[c.as_str()])).collect();
    conn.execute(&sql, rusqlite::params_from_iter(values))?;
    Ok(())
}

/// Удаление строки по первичному ключу.
pub fn delete_row(conn: &Connection, table: &str, row_id: &str) -> Result<(), rusqlite::Error> {
    let pk = pk_columns(conn, table)?;
    let parts = split_row_id(row_id);
    let cond = pk.iter().map(|c| format!("{c} IS ?")).collect::<Vec<_>>().join(" AND ");
    let sql = format!("DELETE FROM {table} WHERE {cond}");
    conn.execute(&sql, rusqlite::params_from_iter(parts.iter().map(|p| p as &dyn rusqlite::types::ToSql)))?;
    Ok(())
}

/// Каноничная сериализация: serde_json без feature preserve_order держит
/// ключи объектов в BTreeMap — сортировка на каждом уровне бесплатна.
pub fn canonical(row: &Value) -> String {
    serde_json::to_string(row).unwrap_or_default()
}

/// Нормализация строки для сравнений: убрано метаполе version (сравнивается
/// отдельно) и null-значения — записанная в базу строка при чтении обрастает
/// null-колонками, которых в исходном JSON не было; семантически это одно и то же.
pub fn normalized(v: &Value) -> Value {
    let mut m = v.as_object().cloned().unwrap_or_default();
    m.remove("version");
    m.retain(|_, val| !val.is_null());
    Value::Object(m)
}

/// Одинаковое содержимое с точностью до version и null-колонок.
pub fn same_content(a: &Value, b: &Value) -> bool {
    canonical(&normalized(a)) == canonical(&normalized(b))
}
