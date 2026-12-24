// S2 — серии: создание, перенос одного занятия, отмена — сходятся корректно,
// развёртки двух процессов совпадают (пункт 2 чек-листа T2.4).
// Правки повторяют боевые вызовы UI (src/lib/lessonActions.ts), не «похожие».
// Даты — понедельник через 2 недели: ночные часы и границы суток не участвуют.
// Запуск: node scripts/sync-accept/s2-series.mjs
import { scenario, invoke, convergeEqual, waitConverge, log } from './harness.mjs';

function studentInput(name) {
  return {
    name, email: null, phone: null, messenger: null, parents: null,
    parentName: null, parentPhone: null, parentMessenger: null, birthDate: null,
    notes: '', lessonNote: '', timezone: null, defaultCost: null, defaultCurrency: null,
    defaultLink: null, defaultDuration: null, color: null, paidLessons: 0,
    paymentReminderMode: 'manual', reminderAfterHours: 24, reminderWeekday: null, reminderMonthDay: null,
  };
}

// Понедельник через две недели, 15:00 UTC — вдали от полуночи и сегодняшних дат.
function seriesStart() {
  const d = new Date();
  d.setUTCDate(d.getUTCDate() + ((8 - d.getUTCDay()) % 7 || 7) + 7); // ближайший понедельник + неделя
  d.setUTCHours(15, 0, 0, 0);
  return d;
}

function lessonInput(studentId, startIso, extra = {}) {
  return {
    subject: 'Математика',
    startAt: startIso,
    durationMinutes: 60,
    cost: 50, currency: 'BYN', link: null,
    notes: '', materials: '', materialsLink: null,
    status: 'scheduled', paymentStatus: 'unpaid',
    recurrenceRule: null, recurrenceParentId: null, recurrenceInstanceDate: null,
    color: null,
    students: [{ studentId, cost: 50, currency: 'BYN', paymentStatus: 'unpaid' }],
    reminders: [1440, 15],
    force: true, // пересечения в сценарии исключены конструкцией — диалоги ни к чему
    ...extra,
  };
}

async function expanded(cdpPort, from, to) {
  return invoke(cdpPort, 'get_expanded_lessons', { from, to });
}

const ok = await scenario('S2: серии — создание, перенос, отмена', async ({ a, b }) => {
  // 1. ученик и еженедельная серия на A
  const student = await invoke(a.cdpPort, 'create_student', { input: studentInput('Мария-серии') });
  const start = seriesStart();
  const series = await invoke(a.cdpPort, 'create_lesson', {
    input: lessonInput(student.id, start.toISOString(), { recurrenceRule: 'FREQ=WEEKLY' }),
  });
  if (!series?.id) throw new Error('серия не создалась на A');
  log(`серия ${series.id.slice(0, 8)} создана на A, старт ${start.toISOString()}`);

  const from = new Date(start.getTime() - 86400_000).toISOString();
  const to = new Date(start.getTime() + 28 * 86400_000).toISOString();

  // ждём сходимости баз, затем сверяем развёртки
  await waitConverge(a.dir, b.dir);
  const expA1 = await expanded(a.cdpPort, from, to);
  const expB1 = await expanded(b.cdpPort, from, to);
  if (expA1.length < 3) throw new Error(`развёртка на A скудная: ${expA1.length} экземпляров`);
  if (JSON.stringify(expA1) !== JSON.stringify(expB1)) {
    throw new Error(`развёртки разошлись до правок: A=${expA1.length} B=${expB1.length}`);
  }
  log(`развёртки совпадают: ${expA1.length} экземпляров серии`);

  // 2. перенос второго экземпляра на B боевым путём:
  // create_lesson с recurrenceParentId+recurrenceInstanceDate и новым startAt
  const instances = expA1.filter((l) => l.recurrenceParentId === series.id || l.id.startsWith(series.id));
  const sorted = [...instances].sort((x, y) => x.startAt.localeCompare(y.startAt));
  const second = sorted[1];
  if (!second) throw new Error('второй экземпляр серии не найден в развёртке');
  const parentId = series.id;
  const instanceDate = second.recurrenceInstanceDate || second.startAt;
  const movedStart = new Date(new Date(instanceDate).getTime() + 2 * 3600_000); // +2 часа
  await invoke(b.cdpPort, 'create_lesson', {
    input: lessonInput(student.id, movedStart.toISOString(), {
      recurrenceParentId: parentId,
      recurrenceInstanceDate: instanceDate,
    }),
  });
  log('второй экземпляр перенесён на +2ч со стороны B');
  await waitConverge(a.dir, b.dir);

  const expA2 = await expanded(a.cdpPort, from, to);
  const expB2 = await expanded(b.cdpPort, from, to);
  if (JSON.stringify(expA2) !== JSON.stringify(expB2)) throw new Error('развёртки разошлись после переноса');
  const moved = expA2.find((l) => (l.recurrenceInstanceDate || '') === instanceDate && l.startAt === movedStart.toISOString());
  if (!moved) throw new Error('перенесённый экземпляр не виден в развёртке на новом месте');
  log('перенос виден одинаково на обоих, развёртки равны');

  // 3. отмена третьего экземпляра на A боевым путём:
  // create_lesson cancelled со startAt ровно в слот (подавляет экземпляр)
  const third = sorted[2];
  const thirdDate = third.recurrenceInstanceDate || third.startAt;
  await invoke(a.cdpPort, 'create_lesson', {
    input: lessonInput(student.id, thirdDate, {
      recurrenceParentId: parentId,
      recurrenceInstanceDate: thirdDate,
      status: 'cancelled',
    }),
  });
  log('третий экземпляр отменён со стороны A');
  await waitConverge(a.dir, b.dir);

  const expA3 = await expanded(a.cdpPort, from, to);
  const expB3 = await expanded(b.cdpPort, from, to);
  if (JSON.stringify(expA3) !== JSON.stringify(expB3)) throw new Error('развёртки разошлись после отмены');
  const cancelledThird = expA3.find((l) => (l.recurrenceInstanceDate || '') === thirdDate);
  if (cancelledThird && cancelledThird.status !== 'cancelled') {
    throw new Error('отменённый экземпляр виден активным — подавление не сработало');
  }
  log('отмена сходится, развёртки равны');

  // 4. удаление всей серии со стороны B
  await invoke(b.cdpPort, 'delete_lesson_series_from_instance', { id: parentId, instanceDate: sorted[0].startAt });
  log('серия удалена целиком со стороны B');
  await waitConverge(a.dir, b.dir);

  const expA4 = await expanded(a.cdpPort, from, to);
  const expB4 = await expanded(b.cdpPort, from, to);
  if (expA4.length !== 0 || expB4.length !== 0) {
    throw new Error(`после удаления серии развёртка не пуста: A=${expA4.length} B=${expB4.length}`);
  }
  // повторный цикл ничего не воскрешает: ждём ещё один обмен и проверяем снова
  await new Promise((r) => setTimeout(r, 12_000));
  const expA5 = await expanded(a.cdpPort, from, to);
  if (expA5.length !== 0) throw new Error('зомби: серия воскресла после удаления и повторного цикла');
  const diff = convergeEqual(a.dir, b.dir);
  if (diff) throw new Error(`базы разошлись в финале:\n${diff.join('\n')}`);
  log('серия удалена везде, зомби нет, базы сходятся построчно');
});

process.exit(ok ? 0 : 1);
