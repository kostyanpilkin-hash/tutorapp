// Сеет синтетические данные в базу песочницы (TUTOR_APP_DATA_DIR или ./sandbox).
// Только вымышленные имена. Идемпотентен: полностью пересоздаёт тестовый набор.
// Запуск: node scripts/sandbox/seed.mjs
import { DatabaseSync } from 'node:sqlite';
import { mkdirSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const dir = process.env.TUTOR_APP_DATA_DIR || join(root, 'sandbox');
mkdirSync(dir, { recursive: true });
const db = new DatabaseSync(join(dir, 'tutor.db'));

// Схему создаёт приложение при первом запуске — посев возможен только после него.
const hasSchema = db.prepare("SELECT count(*) AS n FROM sqlite_master WHERE type='table' AND name='students'").get().n > 0;
if (!hasSchema) {
  console.error('схемы нет: сначала запусти песочницу один раз (scripts/sandbox/run.sh), закрой её — и повтори посев');
  process.exit(1);
}

const now = Date.now();
const iso = (ms) => new Date(ms).toISOString();
const MIN = 60000;
const uid = (() => { let n = 0; return () => `seed-${(++n).toString().padStart(4, '0')}`; })();

// Настройки: язык, таймзона, время дайджестов — через минуту от посева,
// чтобы сводки прилетали сами, без суточного ожидания.
const tz = Intl.DateTimeFormat().resolvedOptions().timeZone || 'Europe/Minsk';
const inOneMin = new Date(now + MIN);
const hhmm = `${String(inOneMin.getHours()).padStart(2, '0')}:${String(inOneMin.getMinutes()).padStart(2, '0')}`;
const set = db.prepare('INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)');
set.run('language', 'ru');
set.run('timezone', tz);
set.run('tg_digest_time', hhmm);
set.run('tg_evening_time', hhmm);
console.log(`таймзона ${tz}, дайджесты настроены на ${hhmm}`);

// Чистим прежний посев (каскады снесут связанное)
db.exec("PRAGMA busy_timeout=5000");
db.exec("DELETE FROM homework WHERE id LIKE 'seed-%' OR student_id LIKE 'seed-%' OR lesson_key LIKE 'seed%'");
db.exec("DELETE FROM lesson_reviews WHERE student_id LIKE 'seed-%' OR lesson_id LIKE 'seed-%'");
db.exec("DELETE FROM lesson_students WHERE lesson_id LIKE 'seed-%'");
db.exec("DELETE FROM lessons WHERE id LIKE 'seed-%'");
db.exec("DELETE FROM students WHERE id LIKE 'seed-%'");

const insStudent = db.prepare(`INSERT INTO students
  (id, name, notes, timezone, default_cost, default_currency, default_duration, paid_lessons, archived, created_at, updated_at)
  VALUES (?, ?, '', ?, ?, ?, 60, 0, ?, ?, ?)`);
const insLesson = db.prepare(`INSERT INTO lessons
  (id, student_name, subject, start_at, duration_minutes, cost, currency, status, payment_status, recurrence_rule, created_at, updated_at)
  VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`);
const insLS = db.prepare(`INSERT INTO lesson_students (lesson_id, student_id, cost, currency, payment_status) VALUES (?, ?, ?, ?, 'unpaid')`);
const insHw = db.prepare(`INSERT INTO homework
  (id, student_id, text, assigned_at, due_at, status, created_at, updated_at)
  VALUES (?, ?, ?, ?, ?, 'active', ?, ?)`);

// Ученики: двое активных, один должник, один архивный со старым долгом
const ivan = uid(), maria = uid(), petr = uid(), arch = uid();
insStudent.run(ivan, 'Иван Тестовый', tz, 1500, 'RUB', 0, iso(now), iso(now));
insStudent.run(maria, 'Мария Примерная', tz, 1400, 'RUB', 0, iso(now), iso(now));
insStudent.run(petr, 'Пётр Должников', tz, 1500, 'RUB', 0, iso(now), iso(now));
insStudent.run(arch, 'Архив Старый', tz, 1000, 'RUB', 1, iso(now), iso(now));

// Занятия сегодня: ближнее now+5 (окно старта ±15 и напоминание), второе now+40
const l1 = uid(), l2 = uid();
insLesson.run(l1, 'Иван Тестовый', 'Математика', iso(now + 5 * MIN), 60, 1500, 'RUB', 'scheduled', 'unpaid', null, iso(now), iso(now));
insLS.run(l1, ivan, 1500, 'RUB');
insLesson.run(l2, 'Мария Примерная', 'Английский', iso(now + 40 * MIN), 60, 1400, 'RUB', 'scheduled', 'unpaid', null, iso(now), iso(now));
insLS.run(l2, maria, 1400, 'RUB');

// Недельная серия Петра, начатая 3 недели назад в это же время — сегодня тоже занятие
const l3 = uid();
const seriesStart = now - 21 * 24 * 60 * MIN + 5 * MIN;
const until = new Date(now + 60 * 24 * 60 * MIN).toISOString().replace(/[-:]/g, '').slice(0, 15) + 'Z';
insLesson.run(l3, 'Пётр Должников', 'Физика', iso(seriesStart), 60, 1500, 'RUB', 'scheduled', 'unpaid',
  `FREQ=WEEKLY;UNTIL=${until}`, iso(now), iso(now));
insLS.run(l3, petr, 1500, 'RUB');

// Долг Петра: проведённое вчера занятие без оплаты (разовое, не серия)
const l4 = uid();
insLesson.run(l4, 'Пётр Должников', 'Физика', iso(now - 26 * 60 * MIN), 60, 1500, 'RUB', 'completed', 'unpaid', null, iso(now), iso(now));
insLS.run(l4, petr, 1500, 'RUB');

// Старый долг архивного — должен молчать в напоминаниях
const l5 = uid();
insLesson.run(l5, 'Архив Старый', 'История', iso(now - 30 * 24 * 60 * MIN), 60, 1000, 'RUB', 'completed', 'unpaid', null, iso(now), iso(now));
insLS.run(l5, arch, 1000, 'RUB');

// Домашка Марии со сроком сегодня — строка в дайджесте
insHw.run(uid(), maria, 'Упражнения 5–8, повторить неправильные глаголы', iso(now - 24 * 60 * MIN), iso(now), iso(now), iso(now));

db.close();
console.log('посев готов: 4 ученика, 5 занятий (1 серия), 1 домашка');
console.log(`ближнее занятие через 5 минут: ${iso(now + 5 * MIN)}`);
