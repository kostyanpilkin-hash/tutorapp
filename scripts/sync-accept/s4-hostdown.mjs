// S4 — хост выключен на «день»: две стороны работают автономно, хост
// включается — всё сходится, ничего не потеряно (пункт 4 чек-листа T2.4).
//
// Легитимность сжатого времени: версии в обмене — логические счётчики,
// механика нигде не смотрит на стенные часы. «День» здесь — не длительность,
// а накопленная серия правок, включая цепочки (правка объекта, созданного
// в той же автономке). Поэтому сценарий делает ~20 разнообразных правок
// попеременно на двух сторонах, а не одну — сжатие честно.
// Конфликтов специально нет: перезаписей после сходимости быть не должно.
// Запуск: node scripts/sync-accept/s4-hostdown.mjs
import { scenario, invoke, convergeEqual, waitConverge, startHost, log, openDb } from './harness.mjs';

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
    subject: 'Химия', startAt: startIso, durationMinutes: 60,
    cost: 50, currency: 'BYN', link: null, notes: '', materials: '', materialsLink: null,
    status: 'scheduled', paymentStatus: 'unpaid',
    recurrenceRule: null, recurrenceParentId: null, recurrenceInstanceDate: null, color: null,
    students: [{ studentId, cost: 50, currency: 'BYN', paymentStatus: 'unpaid' }],
    reminders: [15], force: true,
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

const ok = await scenario('S4: хост выключен на «день»', async ({ host, a, b }) => {
  // подготовка при включённом хосте: один общий ученик сходится
  const shared = await invoke(a.cdpPort, 'create_student', { input: studentInput('Общий-доотключения') });
  await waitConverge(a.dir, b.dir);
  log('общий ученик сошёлся, выключаем хост');
  host.stop();

  // «День работы»: ~20 правок попеременно, часть — цепочки внутри автономки
  const created = { students: [], lessons: [], homework: [], reviews: [] };
  const day = new Date(Date.now() + 14 * 86400_000);
  day.setUTCHours(15, 0, 0, 0);
  const iso = (plusHours) => new Date(day.getTime() + plusHours * 3600_000).toISOString();
  const dateOnly = (plusHours) => iso(plusHours).slice(0, 10);

  // ход 1-2: ученики на разных сторонах
  const sA = await invoke(a.cdpPort, 'create_student', { input: studentInput('Автономка-Алла') });
  created.students.push(sA.id);
  const sB = await invoke(b.cdpPort, 'create_student', { input: studentInput('Автономка-Борис') });
  created.students.push(sB.id);

  // ход 3-4: занятия на разных сторонах
  const lA = await invoke(a.cdpPort, 'create_lesson', { input: lessonInput(sA.id, iso(0)) });
  created.lessons.push(lA.id);
  const lB = await invoke(b.cdpPort, 'create_lesson', { input: lessonInput(sB.id, iso(2)) });
  created.lessons.push(lB.id);

  // ход 5: цепочка на A — правка только что созданного в автономке занятия
  const lAfull = await invoke(a.cdpPort, 'get_lesson', { id: lA.id });
  await invoke(a.cdpPort, 'update_lesson', { id: lA.id, input: lessonToInput(lAfull, { notes: 'перенесли кабинет' }) });

  // ход 6: цепочка на B — занятие выполнено
  const lBfull = await invoke(b.cdpPort, 'get_lesson', { id: lB.id });
  await invoke(b.cdpPort, 'update_lesson', { id: lB.id, input: lessonToInput(lBfull, { status: 'completed' }) });

  // ход 7-8: серия на A, второе занятие общего ученика на B
  const series = await invoke(a.cdpPort, 'create_lesson', {
    input: lessonInput(sA.id, iso(26), { recurrenceRule: 'FREQ=WEEKLY' }),
  });
  created.lessons.push(series.id);
  const lShared = await invoke(b.cdpPort, 'create_lesson', { input: lessonInput(shared.id, iso(4)) });
  created.lessons.push(lShared.id);

  // ход 9-10: цепочка серии на A — перенос первого экземпляра; правка ученика на B
  const expA = await invoke(a.cdpPort, 'get_expanded_lessons', {
    from: iso(20), to: iso(200),
  });
  const inst = expA.filter((l) => (l.recurrenceParentId || '') === series.id || l.id.startsWith(series.id))
    .sort((x, y) => x.startAt.localeCompare(y.startAt))[0];
  if (inst) {
    const instDate = inst.recurrenceInstanceDate || inst.startAt;
    await invoke(a.cdpPort, 'create_lesson', {
      input: lessonInput(sA.id, new Date(new Date(instDate).getTime() + 3600_000).toISOString(), {
        recurrenceParentId: series.id, recurrenceInstanceDate: instDate,
      }),
    });
  }
  const sBfull = await invoke(b.cdpPort, 'get_student', { id: sB.id });
  await invoke(b.cdpPort, 'update_student', {
    id: sB.id, input: { ...studentInput('Автономка-Борис'), notes: 'просил переносить на вечер' },
  });
  void sBfull;

  // ход 11-12: домашка на двух сторонах
  const hwA = await invoke(a.cdpPort, 'homework_create', {
    input: { studentId: sA.id, text: 'параграф 5, задачи 1-10', dueAt: dateOnly(48), lessonKey: null },
  });
  created.homework.push(hwA.id);
  const hwB = await invoke(b.cdpPort, 'homework_create', {
    input: { studentId: sB.id, text: 'повторить формулы', dueAt: dateOnly(50), lessonKey: null },
  });
  created.homework.push(hwB.id);

  // ход 13-14: отзывы на выполненные занятия
  const rvA = await invoke(a.cdpPort, 'review_upsert', {
    input: { lessonId: lA.id, lessonDate: dateOnly(0), studentId: sA.id, mood: 'fire', phrase: null, text: 'хорошо поработали', visibleToStudent: false },
  });
  if (rvA?.id) created.reviews.push(rvA.id);
  const rvB = await invoke(b.cdpPort, 'review_upsert', {
    input: { lessonId: lB.id, lessonDate: dateOnly(2), studentId: sB.id, mood: 'ok', phrase: null, text: 'нормально', visibleToStudent: false },
  });
  if (rvB?.id) created.reviews.push(rvB.id);

  // ход 15-16: удаление в автономке на каждой стороне
  const tmpA = await invoke(a.cdpPort, 'create_lesson', { input: lessonInput(sA.id, iso(6)) });
  await invoke(a.cdpPort, 'delete_lesson', { id: tmpA.id });
  const tmpB = await invoke(b.cdpPort, 'create_lesson', { input: lessonInput(sB.id, iso(8)) });
  await invoke(b.cdpPort, 'delete_lesson', { id: tmpB.id });

  // ход 17-18: правка домашки, галочка выполнения
  await invoke(a.cdpPort, 'homework_update', {
    id: hwA.id, text: 'параграф 5, задачи 1-12', dueAt: dateOnly(48),
  });
  await invoke(b.cdpPort, 'homework_check', { id: hwB.id, result: 'done', decision: 'close', dueAt: null });

  // ход 19-20: ещё по занятию в самом конце «дня»
  const lateA = await invoke(a.cdpPort, 'create_lesson', { input: lessonInput(shared.id, iso(10)) });
  created.lessons.push(lateA.id);
  const lateB = await invoke(b.cdpPort, 'create_lesson', { input: lessonInput(shared.id, iso(12)) });
  created.lessons.push(lateB.id);

  log('«день» отработан: ~20 правок, включая цепочки и удаления. Включаем хост');
  await startHost({});
  await waitConverge(a.dir, b.dir, { timeoutMs: 90_000 });
  log('базы сошлись построчно — проверяем потери');

  // ничего не потеряно: все созданные id присутствуют в обеих базах
  const missing = [];
  for (const [table, ids] of [['students', created.students], ['lessons', created.lessons], ['homework', created.homework]]) {
    for (const id of ids) {
      for (const [side, dir] of [['A', a.dir], ['B', b.dir]]) {
        const db = openDb(dir);
        try {
          if (!db.prepare(`SELECT 1 FROM ${table} WHERE id = ?`).get(id)) missing.push(`${table}/${id.slice(0, 8)} на ${side}`);
        } finally { db.close(); }
      }
    }
  }
  if (missing.length) throw new Error(`потери после «дня» автономки: ${missing.join(', ')}`);
  log('все созданные объекты живы в обеих базах — потерь нет');

  // удалённые в автономке не воскресли
  for (const [side, dir] of [['A', a.dir], ['B', b.dir]]) {
    const db = openDb(dir);
    try {
      if (db.prepare('SELECT 1 FROM lessons WHERE id = ?').get(tmpA.id)) throw new Error(`зомби tmpA на ${side}`);
      if (db.prepare('SELECT 1 FROM lessons WHERE id = ?').get(tmpB.id)) throw new Error(`зомби tmpB на ${side}`);
    } finally { db.close(); }
  }
  log('удалённое в автономке осталось удалённым — зомби нет');

  // перезаписей быть не должно: конфликтов в сценарии не создавалось
  for (const inst of [a, b]) {
    const ovs = await invoke(inst.cdpPort, 'list_overwrites');
    if (ovs.length > 0) {
      throw new Error(`${inst.name}: ${ovs.length} перезаписей без единого конфликта в сценарии — ложная лавина`);
    }
  }
  log('перезаписей нет — ложной лавины на независимых правках не случилось');

  const diff = convergeEqual(a.dir, b.dir);
  if (diff) throw new Error(`базы разошлись в финале:\n${diff.join('\n')}`);
});

process.exit(ok ? 0 : 1);
