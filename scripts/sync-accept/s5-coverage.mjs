// S5 — покрытие таблиц спеки: students, lessons, lesson_students, reminders,
// homework, lesson_reviews — create/update/delete на чередующихся сторонах
// (пункт 5 чек-листа T2.4). Пустая клетка матрицы = FAIL.
// У учеников физического удаления нет — «delete» это архивация (update),
// у lesson_students/reminders удаление — через состав занятия, боевым путём.
// Запуск: node scripts/sync-accept/s5-coverage.mjs
import { scenario, invoke, convergeEqual, waitConverge, log, openDb } from './harness.mjs';

function studentInput(name) {
  return {
    name, email: null, phone: null, messenger: null, parents: null,
    parentName: null, parentPhone: null, parentMessenger: null, birthDate: null,
    notes: '', lessonNote: '', timezone: null, defaultCost: null, defaultCurrency: null,
    defaultLink: null, defaultDuration: null, color: null, paidLessons: 0,
    paymentReminderMode: 'manual', reminderAfterHours: 24, reminderWeekday: null, reminderMonthDay: null,
  };
}

function lessonInput(studentIds, startIso, extra = {}) {
  return {
    subject: 'Английский', startAt: startIso, durationMinutes: 60,
    cost: 50, currency: 'BYN', link: null, notes: '', materials: '', materialsLink: null,
    status: 'scheduled', paymentStatus: 'unpaid',
    recurrenceRule: null, recurrenceParentId: null, recurrenceInstanceDate: null, color: null,
    students: studentIds.map((studentId) => ({ studentId, cost: 50, currency: 'BYN', paymentStatus: 'unpaid' })),
    reminders: [1440, 15], force: true,
    ...extra,
  };
}

function lessonToInput(lesson, patch = {}) {
  return {
    subject: lesson.subject, startAt: lesson.startAt, durationMinutes: lesson.durationMinutes,
    cost: lesson.cost, currency: lesson.currency, link: lesson.link,
    notes: lesson.notes, materials: lesson.materials, materialsLink: lesson.materialsLink,
    status: lesson.status, paymentStatus: lesson.paymentStatus,
    recurrenceRule: lesson.recurrenceRule, recurrenceParentId: lesson.recurrenceParentId,
    recurrenceInstanceDate: lesson.recurrenceInstanceDate, color: lesson.color,
    students: lesson.students.map((s) => ({
      studentId: s.studentId, cost: s.cost, currency: s.currency, paymentStatus: s.paymentStatus,
    })),
    reminders: lesson.reminders.map((r) => r.minutesBefore),
    force: true,
    ...patch,
  };
}

const matrix = [];
function cell(table, op, ok, note = '') {
  matrix.push({ table, op, ok, note });
  log(`${ok ? '✓' : '✗'} ${table} / ${op}${note ? ` — ${note}` : ''}`);
  if (!ok) throw new Error(`клетка матрицы не сошлась: ${table}/${op}${note ? ` (${note})` : ''}`);
}

function query(dir, sql, params = []) {
  const db = openDb(dir);
  try { return db.prepare(sql).all(...params); } finally { db.close(); }
}

function sameRows(table, whereSql, params, dirs) {
  const sets = dirs.map((dir) => JSON.stringify(query(dir, `SELECT * FROM ${table} WHERE ${whereSql}`, params)));
  return sets.every((s) => s === sets[0]);
}

const ok = await scenario('S5: покрытие шести таблиц', async ({ a, b }) => {
  const day = new Date(Date.now() + 14 * 86400_000);
  day.setUTCHours(15, 0, 0, 0);
  const iso = (h) => new Date(day.getTime() + h * 3600_000).toISOString();
  const dateOnly = (h) => iso(h).slice(0, 10);
  const conv = () => waitConverge(a.dir, b.dir);

  // ---- students ----
  const st = await invoke(a.cdpPort, 'create_student', { input: studentInput('Покрытие-Пётр') });
  await conv();
  cell('students', 'create A→B', sameRows('students', 'id = ?', [st.id], [a.dir, b.dir]));

  await invoke(b.cdpPort, 'update_student', { id: st.id, input: { ...studentInput('Покрытие-Пётр'), notes: 'метка-B' } });
  await conv();
  cell('students', 'update B→A', sameRows('students', 'id = ?', [st.id], [a.dir, b.dir])
    && query(a.dir, 'SELECT notes FROM students WHERE id = ?', [st.id])[0]?.notes === 'метка-B');

  await invoke(a.cdpPort, 'archive_student', { id: st.id, archived: true });
  await conv();
  cell('students', 'archive(=delete) A→B', sameRows('students', 'id = ?', [st.id], [a.dir, b.dir])
    && query(b.dir, 'SELECT archived FROM students WHERE id = ?', [st.id])[0]?.archived === 1);

  // второй ученик для состава занятия
  const st2 = await invoke(b.cdpPort, 'create_student', { input: studentInput('Покрытие-Вера') });
  await conv();

  // ---- lessons (+ lesson_students, reminders рождаются составом) ----
  const les = await invoke(a.cdpPort, 'create_lesson', { input: lessonInput([st.id, st2.id], iso(0)) });
  await conv();
  cell('lessons', 'create A→B', sameRows('lessons', 'id = ?', [les.id], [a.dir, b.dir]));
  cell('lesson_students', 'create A→B', sameRows('lesson_students', 'lesson_id = ?', [les.id], [a.dir, b.dir])
    && query(b.dir, 'SELECT * FROM lesson_students WHERE lesson_id = ?', [les.id]).length === 2);
  cell('reminders', 'create A→B', sameRows('reminders', 'lesson_id = ?', [les.id], [a.dir, b.dir])
    && query(b.dir, 'SELECT * FROM reminders WHERE lesson_id = ?', [les.id]).length === 2);

  // update: убираем второго ученика и одно напоминание боевым update на B
  const lesFull = await invoke(b.cdpPort, 'get_lesson', { id: les.id });
  await invoke(b.cdpPort, 'update_lesson', {
    id: les.id,
    input: lessonToInput(lesFull, {
      students: [{ studentId: st.id, cost: 50, currency: 'BYN', paymentStatus: 'unpaid' }],
      reminders: [15],
      notes: 'состав изменён',
    }),
  });
  await conv();
  cell('lessons', 'update B→A', sameRows('lessons', 'id = ?', [les.id], [a.dir, b.dir])
    && query(a.dir, 'SELECT notes FROM lessons WHERE id = ?', [les.id])[0]?.notes === 'состав изменён');
  cell('lesson_students', 'update B→A (состав)', sameRows('lesson_students', 'lesson_id = ?', [les.id], [a.dir, b.dir])
    && query(a.dir, 'SELECT * FROM lesson_students WHERE lesson_id = ?', [les.id]).length === 1);
  cell('reminders', 'update B→A (состав)', sameRows('reminders', 'lesson_id = ?', [les.id], [a.dir, b.dir])
    && query(a.dir, 'SELECT * FROM reminders WHERE lesson_id = ?', [les.id]).length === 1);

  // ---- homework ----
  const hw = await invoke(b.cdpPort, 'homework_create', {
    input: { studentId: st.id, text: 'упражнение 3', dueAt: dateOnly(48), lessonKey: null },
  });
  await conv();
  cell('homework', 'create B→A', sameRows('homework', 'id = ?', [hw.id], [a.dir, b.dir]));

  await invoke(a.cdpPort, 'homework_update', { id: hw.id, text: 'упражнение 3 и 4', dueAt: dateOnly(48) });
  await conv();
  cell('homework', 'update A→B', sameRows('homework', 'id = ?', [hw.id], [a.dir, b.dir])
    && query(b.dir, 'SELECT text FROM homework WHERE id = ?', [hw.id])[0]?.text === 'упражнение 3 и 4');

  await invoke(b.cdpPort, 'homework_delete', { id: hw.id });
  await conv();
  cell('homework', 'delete B→A', query(a.dir, 'SELECT * FROM homework WHERE id = ? AND deleted_at IS NULL', [hw.id]).length === 0
    && query(b.dir, 'SELECT * FROM homework WHERE id = ? AND deleted_at IS NULL', [hw.id]).length === 0
    && sameRows('homework', 'id = ?', [hw.id], [a.dir, b.dir]), 'строка либо ушла, либо помечена удалённой одинаково');

  // ---- lesson_reviews ----
  const rv = await invoke(a.cdpPort, 'review_upsert', {
    input: { lessonId: les.id, lessonDate: dateOnly(0), studentId: st.id, mood: 'fire', phrase: null, text: 'отлично', visibleToStudent: false },
  });
  await conv();
  cell('lesson_reviews', 'create A→B', sameRows('lesson_reviews', 'id = ?', [rv.id], [a.dir, b.dir]));

  await invoke(b.cdpPort, 'review_upsert', {
    input: { lessonId: les.id, lessonDate: dateOnly(0), studentId: st.id, mood: 'tired', phrase: null, text: 'устал к концу', visibleToStudent: false },
  });
  await conv();
  cell('lesson_reviews', 'update B→A', sameRows('lesson_reviews', 'lesson_id = ?', [les.id], [a.dir, b.dir])
    && query(a.dir, 'SELECT text FROM lesson_reviews WHERE id = ?', [rv.id])[0]?.text === 'устал к концу');

  await invoke(a.cdpPort, 'review_delete', { id: rv.id });
  await conv();
  cell('lesson_reviews', 'delete A→B', query(a.dir, 'SELECT * FROM lesson_reviews WHERE id = ? AND deleted_at IS NULL', [rv.id]).length === 0
    && query(b.dir, 'SELECT * FROM lesson_reviews WHERE id = ? AND deleted_at IS NULL', [rv.id]).length === 0
    && sameRows('lesson_reviews', 'id = ?', [rv.id], [a.dir, b.dir]));

  // ---- lessons delete: жёсткое, каскадом забирает состав ----
  await invoke(b.cdpPort, 'delete_lesson', { id: les.id });
  await conv();
  const goneInBoth = query(a.dir, 'SELECT * FROM lessons WHERE id = ?', [les.id]).length === 0
    && query(b.dir, 'SELECT * FROM lessons WHERE id = ?', [les.id]).length === 0;
  const childrenGone = query(a.dir, 'SELECT * FROM lesson_students WHERE lesson_id = ?', [les.id]).length === 0
    && query(b.dir, 'SELECT * FROM lesson_students WHERE lesson_id = ?', [les.id]).length === 0
    && query(a.dir, 'SELECT * FROM reminders WHERE lesson_id = ?', [les.id]).length === 0
    && query(b.dir, 'SELECT * FROM reminders WHERE lesson_id = ?', [les.id]).length === 0;
  cell('lessons', 'delete B→A (каскад состава)', goneInBoth && childrenGone);

  const diff = convergeEqual(a.dir, b.dir);
  if (diff) throw new Error(`базы разошлись в финале:\n${diff.join('\n')}`);
  log(`матрица полная: ${matrix.length} клеток, финальная построчная сходимость`);
  console.log('\nматрица покрытия:');
  for (const m of matrix) console.log(`  ${m.ok ? '✓' : '✗'} ${m.table.padEnd(18)} ${m.op}`);
});

process.exit(ok ? 0 : 1);
