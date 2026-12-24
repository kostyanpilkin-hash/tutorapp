// Эксперимент перед миграцией синхронизации: как ведут себя триггеры SQLite
// в ситуациях, на которые опирается дизайн журнала изменений.
// Прогон: node scripts/sync-trigger-experiment.mjs
// Индикативно для проектирования; авторитетное подтверждение — тесты миграции
// в Rust (та же SQLite, другая обёртка).
import { DatabaseSync } from "node:sqlite";

let failures = 0;
function report(name, facts) {
  console.log(`\n=== ${name} ===`);
  for (const [k, v] of Object.entries(facts)) console.log(`  ${k}: ${v}`);
}
function check(name, cond, detail) {
  if (!cond) {
    failures++;
    console.log(`  !! ОШИБКА ОЖИДАНИЯ: ${name} — ${detail}`);
  } else {
    console.log(`  ok: ${name}`);
  }
}
function mem() {
  const db = new DatabaseSync(":memory:");
  return db;
}
// Стенд: таблица t + журнал срабатываний log. Триггеры в форме, близкой к
// проектной: upd-триггер сам инкрементирует версию вложенным UPDATE.
function stand(db, { bumpGuard = "" } = {}) {
  db.exec(`
    CREATE TABLE t (id TEXT PRIMARY KEY, v TEXT, version INTEGER NOT NULL DEFAULT 1);
    CREATE TABLE log (seq INTEGER PRIMARY KEY AUTOINCREMENT, tag TEXT, note TEXT);
    CREATE TRIGGER trg_ins AFTER INSERT ON t BEGIN
      INSERT INTO log(tag, note) VALUES ('ins', 'v=' || NEW.version);
    END;
    CREATE TRIGGER trg_upd AFTER UPDATE ON t BEGIN
      INSERT INTO log(tag, note) VALUES ('upd', 'v=' || NEW.version);
      UPDATE t SET version = version + 1 WHERE id = NEW.id ${bumpGuard};
    END;
    CREATE TRIGGER trg_del AFTER DELETE ON t BEGIN
      INSERT INTO log(tag, note) VALUES ('del', 'v=' || OLD.version);
    END;
  `);
}
function logs(db) {
  return db.prepare("SELECT tag, note FROM log ORDER BY seq").all();
}
function count(db, tag) {
  return db.prepare("SELECT COUNT(*) c FROM log WHERE tag=?").get(tag).c;
}

// ---------- Сценарий 1: рекурсия версий ----------
{
  const db = mem();
  db.exec("PRAGMA recursive_triggers=OFF");
  stand(db);
  db.prepare("INSERT INTO t(id, v) VALUES ('a','x')").run();
  db.exec("DELETE FROM log");
  db.prepare("UPDATE t SET v='y' WHERE id='a'").run();
  const ver = db.prepare("SELECT version FROM t WHERE id='a'").get().version;
  report("1a. recursive_triggers=OFF, внешний UPDATE", {
    "срабатываний upd": count(db, "upd"),
    "итоговая version": ver,
    лог: JSON.stringify(logs(db)),
  });
  check("1a: ровно одно срабатывание upd", count(db, "upd") === 1, `было ${count(db, "upd")}`);
  check("1a: версия выросла ровно на 1", ver === 2, `version=${ver}`);
  db.close();
}
{
  const db = mem();
  db.exec("PRAGMA recursive_triggers=ON");
  stand(db, { bumpGuard: "AND version < 4" });
  db.prepare("INSERT INTO t(id, v) VALUES ('a','x')").run();
  db.exec("DELETE FROM log");
  db.prepare("UPDATE t SET v='y' WHERE id='a'").run();
  const ver = db.prepare("SELECT version FROM t WHERE id='a'").get().version;
  report("1b. recursive_triggers=ON (контраст, страж version<4)", {
    "срабатываний upd": count(db, "upd"),
    "итоговая version": ver,
  });
  check("1b: при ON рекурсия реально есть", count(db, "upd") > 1, `было ${count(db, "upd")}`);
  db.close();
}
{
  // Ключевой вопрос дизайна: AFTER INSERT триггер делает вложенный UPDATE —
  // срабатывает ли при этом UPDATE-триггер (двойная запись в журнал)?
  for (const mode of ["OFF", "ON"]) {
    const db = mem();
    db.exec(`PRAGMA recursive_triggers=${mode}`);
    db.exec(`
      CREATE TABLE t (id TEXT PRIMARY KEY, v TEXT, version INTEGER NOT NULL DEFAULT 1);
      CREATE TABLE log (seq INTEGER PRIMARY KEY AUTOINCREMENT, tag TEXT);
      CREATE TRIGGER trg_ins AFTER INSERT ON t BEGIN
        INSERT INTO log(tag) VALUES ('ins');
        UPDATE t SET version = version + 1 WHERE id = NEW.id AND version < 3;
      END;
      CREATE TRIGGER trg_upd AFTER UPDATE ON t BEGIN
        INSERT INTO log(tag) VALUES ('upd');
      END;
    `);
    db.prepare("INSERT INTO t(id, v) VALUES ('a','x')").run();
    report(`1c. INSERT-триггер с вложенным UPDATE, recursive=${mode}`, {
      ins: count(db, "ins"),
      upd: count(db, "upd"),
      version: db.prepare("SELECT version FROM t WHERE id='a'").get().version,
    });
    if (mode === "OFF") {
      // Подтверждённый факт: OFF блокирует только саморекурсию (1a), но НЕ
      // кросс-триггеры — вложенный UPDATE из INSERT-триггера вызывает upd-
      // триггер. Вывод дизайна: ins-триггер не должен делать вложенных UPDATE.
      check("1c-OFF: кросс-триггер срабатывает даже при OFF", count(db, "upd") === 1, `upd=${count(db, "upd")}`);
    }
    db.close();
  }
}

// ---------- Сценарий 2: INSERT OR REPLACE ----------
{
  const db = mem();
  db.exec("PRAGMA recursive_triggers=OFF");
  stand(db);
  db.prepare("INSERT INTO t(id, v) VALUES ('a','x')").run();
  db.exec("DELETE FROM log");
  db.prepare("INSERT OR REPLACE INTO t(id, v) VALUES ('a','z')").run();
  report("2. INSERT OR REPLACE по существующей строке", {
    лог: JSON.stringify(logs(db)),
    version: db.prepare("SELECT version FROM t WHERE id='a'").get().version,
  });
  db.close();
}

// ---------- Сценарий 3: upsert ON CONFLICT DO UPDATE ----------
{
  const db = mem();
  db.exec("PRAGMA recursive_triggers=OFF");
  stand(db);
  db.prepare("INSERT INTO t(id, v) VALUES ('a','x')").run();
  db.exec("DELETE FROM log");
  db.prepare("INSERT INTO t(id, v) VALUES ('a','z') ON CONFLICT(id) DO UPDATE SET v=excluded.v").run();
  const afterConflict = logs(db);
  db.exec("DELETE FROM log");
  db.prepare("INSERT INTO t(id, v) VALUES ('b','z') ON CONFLICT(id) DO UPDATE SET v=excluded.v").run();
  report("3. upsert: конфликтная ветка и чистая вставка", {
    "конфликт": JSON.stringify(afterConflict),
    "чистая вставка": JSON.stringify(logs(db)),
  });
  db.close();
}

// ---------- Сценарий 4: каскады FK ----------
{
  for (const fk of ["ON", "OFF"]) {
    const db = mem();
    db.exec(`PRAGMA foreign_keys=${fk}`);
    db.exec(`
      CREATE TABLE parent (id TEXT PRIMARY KEY);
      CREATE TABLE child (id TEXT PRIMARY KEY, parent_id TEXT REFERENCES parent(id) ON DELETE CASCADE);
      CREATE TABLE log (seq INTEGER PRIMARY KEY AUTOINCREMENT, tag TEXT);
      CREATE TRIGGER trg_child_del AFTER DELETE ON child BEGIN
        INSERT INTO log(tag) VALUES ('child_del:' || OLD.id);
      END;
      CREATE TRIGGER trg_parent_del AFTER DELETE ON parent BEGIN
        INSERT INTO log(tag) VALUES ('parent_del:' || OLD.id);
      END;
      INSERT INTO parent VALUES ('p');
      INSERT INTO child VALUES ('c1','p'), ('c2','p');
    `);
    db.prepare("DELETE FROM parent WHERE id='p'").run();
    const childRows = db.prepare("SELECT COUNT(*) c FROM child").get().c;
    const tags = db.prepare("SELECT tag FROM log ORDER BY seq").all().map(r => r.tag);
    report(`4. ON DELETE CASCADE, foreign_keys=${fk}`, {
      лог: JSON.stringify(tags),
      "осталось child-строк": childRows,
    });
    if (fk === "ON") {
      const childDels = db.prepare("SELECT COUNT(*) c FROM log WHERE tag LIKE 'child_del%'").get().c;
      check("4: del-триггер child срабатывает на каждую каскадную строку", childDels === 2, `child_del=${childDels}`);
    }
    db.close();
  }
  // self-FK, как lessons.recurrence_parent_id
  const db = mem();
  db.exec("PRAGMA foreign_keys=ON");
  db.exec(`
    CREATE TABLE lessons (id TEXT PRIMARY KEY, parent_id TEXT REFERENCES lessons(id) ON DELETE CASCADE);
    CREATE TABLE log (seq INTEGER PRIMARY KEY AUTOINCREMENT, tag TEXT);
    CREATE TRIGGER trg_del AFTER DELETE ON lessons BEGIN
      INSERT INTO log(tag) VALUES ('del:' || OLD.id);
    END;
    INSERT INTO lessons VALUES ('parent', NULL), ('exc1','parent'), ('exc2','parent');
  `);
  db.prepare("DELETE FROM lessons WHERE id='parent'").run();
  const tags = db.prepare("SELECT tag FROM log ORDER BY seq").all().map(r => r.tag);
  report("4b. self-FK каскад (дети серии)", { лог: JSON.stringify(tags) });
  db.close();
}

// ---------- Сценарий 5: WHEN и подзапросы ----------
{
  const db = mem();
  db.exec("CREATE TABLE t (id TEXT PRIMARY KEY); CREATE TABLE ctl (k TEXT PRIMARY KEY, v TEXT); CREATE TABLE outbox (x TEXT)");
  let whenOk = true, whenErr = "";
  try {
    db.exec(`CREATE TRIGGER trg AFTER INSERT ON t WHEN NOT EXISTS (SELECT 1 FROM ctl WHERE k='suppress' AND v='1') BEGIN
      INSERT INTO outbox VALUES (NEW.id);
    END`);
  } catch (e) {
    whenOk = false;
    whenErr = String(e.message || e);
  }
  report("5. WHEN NOT EXISTS (SELECT…) в CREATE TRIGGER", {
    "создание удалось": whenOk,
    "ошибка": whenErr || "-",
  });
  db.close();
}

// ---------- Сценарий 6: семантика NEW/OLD и согласованность версии ----------
{
  const db = mem();
  db.exec("PRAGMA recursive_triggers=OFF");
  db.exec(`
    CREATE TABLE t (id TEXT PRIMARY KEY, v TEXT, version INTEGER NOT NULL DEFAULT 1);
    CREATE TABLE outbox (seq INTEGER PRIMARY KEY AUTOINCREMENT, row_id TEXT, ver_in_trigger INTEGER, ver_after_bump INTEGER);
    CREATE TRIGGER trg_upd AFTER UPDATE ON t BEGIN
      UPDATE t SET version = version + 1 WHERE id = NEW.id;
      INSERT INTO outbox(row_id, ver_in_trigger, ver_after_bump)
        VALUES (NEW.id, NEW.version, (SELECT version FROM t WHERE id = NEW.id));
    END;
    INSERT INTO t(id, v) VALUES ('a','x');
  `);
  db.prepare("UPDATE t SET v='y' WHERE id='a'").run();
  const row = db.prepare("SELECT * FROM outbox").get();
  const finalVer = db.prepare("SELECT version FROM t WHERE id='a'").get().version;
  report("6. NEW.version vs фактическая после bump", {
    "NEW.version в момент срабатывания": row.ver_in_trigger,
    "версия строки после вложенного bump (чтение из триггера)": row.ver_after_bump,
    "финальная версия строки": finalVer,
  });
  check("6: NEW.version = значение внешнего оператора (1)", row.ver_in_trigger === 1, `было ${row.ver_in_trigger}`);
  check("6: после bump версия 2 и читается уже внутри триггера", row.ver_after_bump === 2 && finalVer === 2, "");
  db.close();
}

// ---------- Сценарий 7: подавление внутри транзакции ----------
{
  const db = mem();
  db.exec("PRAGMA recursive_triggers=OFF");
  // Проектная форма: in-body подавление (не зависит от ответа сценария 5).
  db.exec(`
    CREATE TABLE ctl (k TEXT PRIMARY KEY, v TEXT);
    CREATE TABLE t (id TEXT PRIMARY KEY, v TEXT, version INTEGER NOT NULL DEFAULT 1);
    CREATE TABLE outbox (seq INTEGER PRIMARY KEY AUTOINCREMENT, row_id TEXT);
    CREATE TRIGGER trg_ins AFTER INSERT ON t BEGIN
      INSERT INTO outbox(row_id)
        SELECT NEW.id WHERE NOT EXISTS (SELECT 1 FROM ctl WHERE k='suppress' AND v='1');
    END;
    CREATE TRIGGER trg_upd AFTER UPDATE ON t BEGIN
      INSERT INTO outbox(row_id)
        SELECT NEW.id WHERE NOT EXISTS (SELECT 1 FROM ctl WHERE k='suppress' AND v='1');
    END;
  `);
  db.exec("INSERT INTO t VALUES ('plain','x',1)");
  const plainCount = db.prepare("SELECT COUNT(*) c FROM outbox").get().c;
  db.exec(`
    BEGIN;
    INSERT INTO ctl VALUES ('suppress','1');
    INSERT INTO t VALUES ('remote','x',1);
    UPDATE t SET v='z' WHERE id='remote';
    DELETE FROM ctl WHERE k='suppress';
    COMMIT;
  `);
  const afterTx = db.prepare("SELECT COUNT(*) c FROM outbox").get().c;
  db.exec("INSERT INTO t VALUES ('after','x',1)");
  const finalCount = db.prepare("SELECT COUNT(*) c FROM outbox").get().c;
  report("7. Подавление внутри транзакции (in-body форма)", {
    "без подавления": plainCount,
    "после подавленной транзакции (insert+update)": afterTx,
    "после снятия подавления": finalCount,
  });
  check("7: вне подавления пишется", plainCount === 1, "");
  check("7: внутри — ни одной записи", afterTx === 1, `outbox=${afterTx}`);
  check("7: после снятия снова пишется", finalCount === 2, "");
  db.close();
}

console.log(failures === 0 ? "\nВСЕ ОЖИДАНИЯ СОШЛИСЬ" : `\nПРОВАЛОВ: ${failures}`);
process.exit(failures === 0 ? 0 : 1);
