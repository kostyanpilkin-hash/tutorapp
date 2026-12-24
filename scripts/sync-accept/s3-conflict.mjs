// S3 — конфликт на одном занятии: победившая правка видна, проигравшая
// доступна для восстановления (пункт 3 чек-листа T2.4).
// Механика: хост убит, обе стороны правят заметки одного занятия с одной
// базовой версии — настоящая ничья. Хост поднимается, правки встречаются.
// Детерминированный тай-брейк обязан дать одинакового победителя на обеих
// сторонах — сходимость важнее конкретного исхода.
// Запуск: node scripts/sync-accept/s3-conflict.mjs
import { scenario, invoke, convergeEqual, waitConverge, startHost, waitFor, log, openDb, rows } from './harness.mjs';

function studentInput(name) {
  return {
    name, email: null, phone: null, messenger: null, parents: null,
    parentName: null, parentPhone: null, parentMessenger: null, birthDate: null,
    notes: '', lessonNote: '', timezone: null, defaultCost: null, defaultCurrency: null,
    defaultLink: null, defaultDuration: null, color: null, paidLessons: 0,
    paymentReminderMode: 'manual', reminderAfterHours: 24, reminderWeekday: null, reminderMonthDay: null,
  };
}

function lessonInput(studentId, startIso, extra = {}) {
  return {
    subject: 'Физика', startAt: startIso, durationMinutes: 60,
    cost: 50, currency: 'BYN', link: null, notes: '', materials: '', materialsLink: null,
    status: 'scheduled', paymentStatus: 'unpaid',
    recurrenceRule: null, recurrenceParentId: null, recurrenceInstanceDate: null, color: null,
    students: [{ studentId, cost: 50, currency: 'BYN', paymentStatus: 'unpaid' }],
    reminders: [15], force: true,
    ...extra,
  };
}

// Аналог lessonToInput из src/types/lesson.ts — снимок для update_lesson.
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

function lessonNotes(dir, id) {
  const db = openDb(dir);
  try {
    return db.prepare('SELECT notes FROM lessons WHERE id = ?').get(id)?.notes ?? null;
  } finally { db.close(); }
}

const ok = await scenario('S3: конфликт и возврат проигравшей', async ({ host, a, b }) => {
  // подготовка: ученик и занятие на A, сходимость
  const student = await invoke(a.cdpPort, 'create_student', { input: studentInput('Иван-конфликт') });
  const start = new Date(Date.now() + 14 * 86400_000);
  start.setUTCHours(15, 0, 0, 0);
  const lesson = await invoke(a.cdpPort, 'create_lesson', {
    input: lessonInput(student.id, start.toISOString()),
  });
  await waitConverge(a.dir, b.dir);
  log(`занятие ${lesson.id.slice(0, 8)} сошлось на обеих сторонах`);

  // хост убит — автономные правки одного занятия с одной базовой версии
  host.stop();
  log('хост остановлен, стороны правят независимо');
  const lessonA = await invoke(a.cdpPort, 'get_lesson', { id: lesson.id });
  await invoke(a.cdpPort, 'update_lesson', {
    id: lesson.id, input: lessonToInput(lessonA, { notes: 'вариант-А' }),
  });
  const lessonB = await invoke(b.cdpPort, 'get_lesson', { id: lesson.id });
  await invoke(b.cdpPort, 'update_lesson', {
    id: lesson.id, input: lessonToInput(lessonB, { notes: 'вариант-Б' }),
  });
  log('вариант-А записан на A, вариант-Б на B — ничья по версиям');

  // хост возвращается (лента на диске пережила остановку — как в жизни)
  await startHost({});
  await waitConverge(a.dir, b.dir, { timeoutMs: 60_000 });

  const notesA = lessonNotes(a.dir, lesson.id);
  const notesB = lessonNotes(b.dir, lesson.id);
  if (notesA !== notesB) {
    throw new Error(`КРИТИЧНО: базы не сошлись в победителе: A=${notesA} B=${notesB} — тай-брейк не детерминирован`);
  }
  if (!['вариант-А', 'вариант-Б'].includes(notesA)) {
    throw new Error(`победитель — не один из вариантов: ${notesA}`);
  }
  log(`победитель одинаков на обеих: «${notesA}»`);

  // перезапись с проигравшим видна (хотя бы на одной стороне)
  await waitFor(async () => {
    const la = await invoke(a.cdpPort, 'list_overwrites');
    const lb = await invoke(b.cdpPort, 'list_overwrites');
    return la.length + lb.length > 0;
  }, { timeoutMs: 20_000, label: 'перезапись в журнале' });
  const ovsA = await invoke(a.cdpPort, 'list_overwrites');
  const ovsB = await invoke(b.cdpPort, 'list_overwrites');
  const ovs = [...ovsA.map((o) => ({ ...o, side: 'A' })), ...ovsB.map((o) => ({ ...o, side: 'B' }))]
    .filter((o) => o.table_name === 'lessons' && o.row_id === lesson.id);
  if (ovs.length === 0) throw new Error('перезаписи по занятию нет ни на одной стороне');
  const ov = ovs[0];
  const loser = JSON.parse(ov.loser_json);
  const winnerNotes = notesA;
  const loserNotes = winnerNotes === 'вариант-А' ? 'вариант-Б' : 'вариант-А';
  if (loser.notes !== loserNotes) {
    throw new Error(`проигравший в перезаписи не тот: ожидали «${loserNotes}», там «${loser.notes}»`);
  }
  log(`перезапись на стороне ${ov.side}: проигравшая «${loserNotes}» цела, победившая «${winnerNotes}» видна`);

  // возврат проигравшей — она становится новой правкой и сходится везде
  await invoke(ov.side === 'A' ? a.cdpPort : b.cdpPort, 'restore_overwrite', { id: ov.id });
  log('проигравшая возвращена, ждём сходимости');
  await waitConverge(a.dir, b.dir, { timeoutMs: 60_000 });
  const finalA = lessonNotes(a.dir, lesson.id);
  const finalB = lessonNotes(b.dir, lesson.id);
  if (finalA !== loserNotes || finalB !== loserNotes) {
    throw new Error(`после возврата содержимое не сошлось в проигравшую: A=${finalA} B=${finalB}`);
  }
  log(`возвращённая версия «${loserNotes}» — жива на обеих сторонах`);

  const diff = convergeEqual(a.dir, b.dir);
  if (diff) throw new Error(`базы разошлись в финале:\n${diff.join('\n')}`);
  log('финальная построчная сходимость по всем таблицам');
});

process.exit(ok ? 0 : 1);
