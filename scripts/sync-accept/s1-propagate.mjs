// S1 — правки доезжают в обе стороны за ≤ 30 секунд (пункт 1 чек-листа T2.4).
// Правки — боевыми командами через CDP, замеры — от конца команды до
// появления строки в sqlite другого экземпляра. Три прогона в каждую сторону:
// один замер мог быть везением фазы таймеров.
// Запуск: node scripts/sync-accept/s1-propagate.mjs
import { DatabaseSync } from 'node:sqlite';
import { scenario, invoke, waitFor, convergeEqual, log } from './harness.mjs';

function studentInput(name) {
  return {
    name, email: null, phone: null, messenger: null, parents: null,
    parentName: null, parentPhone: null, parentMessenger: null, birthDate: null,
    notes: '', lessonNote: '', timezone: null, defaultCost: null, defaultCurrency: null,
    defaultLink: null, defaultDuration: null, color: null, paidLessons: 0,
    paymentReminderMode: 'manual', reminderAfterHours: 24, reminderWeekday: null, reminderMonthDay: null,
  };
}

function studentByName(dbPath, name) {
  const db = new DatabaseSync(dbPath);
  try {
    return db.prepare('SELECT * FROM students WHERE name = ?').get(name) || null;
  } finally { db.close(); }
}

/// Создать ученика на src и замерить, за сколько имя появится в базе dst.
async function measurePropagation(srcInst, dstInst, name) {
  const created = await invoke(srcInst.cdpPort, 'create_student', { input: studentInput(name) });
  if (!created?.id) throw new Error(`create_student на ${srcInst.name} не вернул id`);
  const ms = await waitFor(() => studentByName(dstInst.dbPath, name) !== null, {
    timeoutMs: 31_000, intervalMs: 400, label: `доставка ${name} на ${dstInst.name}`,
  });
  return { ms, id: created.id };
}

const ok = await scenario('S1: распространение правок ≤ 30 с', async ({ a, b }) => {
  const timings = [];
  for (let i = 1; i <= 3; i++) {
    const { ms } = await measurePropagation(a, b, `Иван-прогон-${i}`);
    timings.push({ dir: 'A→B', run: i, ms });
    log(`A→B прогон ${i}: ${ms} мс`);
    if (ms > 30_000) throw new Error(`A→B прогон ${i}: ${ms} мс > 30 с`);
  }

  // обратная сторона: правка существующей строки на B → видна на A
  const base = studentByName(a.dbPath, 'Иван-прогон-1');
  if (!base) throw new Error('базовый ученик не найден на A');
  for (let i = 1; i <= 3; i++) {
    const newName = `Иван-переименован-${i}`;
    await invoke(b.cdpPort, 'update_student', { id: base.id, input: studentInput(newName) });
    const ms = await waitFor(() => studentByName(a.dbPath, newName) !== null, {
      timeoutMs: 31_000, intervalMs: 400, label: `доставка переименования на A`,
    });
    timings.push({ dir: 'B→A', run: i, ms });
    log(`B→A прогон ${i}: ${ms} мс`);
    if (ms > 30_000) throw new Error(`B→A прогон ${i}: ${ms} мс > 30 с`);
    if (i < 3) await new Promise((r) => setTimeout(r, 500)); // разносим правки по разным тикам
  }

  const diff = convergeEqual(a.dir, b.dir);
  if (diff) throw new Error(`базы разошлись:\n${diff.join('\n')}`);
  log('базы сходятся построчно по всем 12 таблицам');

  const worst = Math.max(...timings.map((t) => t.ms));
  const avg = timings.reduce((s, t) => s + t.ms, 0) / timings.length;
  log(`итог: худший ${worst} мс, средний ${Math.round(avg)} мс — бюджет 30 с`);
});

process.exit(ok ? 0 : 1);
